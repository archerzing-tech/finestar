use axum::body::Body;
use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::{Json, Router};
use finestar_core::gateway::{router, AuthSettings, GatewayState};
use finestar_core::live::LiveMetrics;
use finestar_core::telemetry::{RequestEvent, TelemetryHandle};
use futures_util::StreamExt;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::{Arc, RwLock};
use std::time::Duration;

struct MockState {
    hits: AtomicUsize,
    with_usage: bool,
    auth_seen: Arc<RwLock<Option<String>>>,
}

async fn chat(State(st): State<Arc<MockState>>, headers: axum::http::HeaderMap, Json(body): Json<Value>) -> axum::response::Response {
    st.hits.fetch_add(1, Ordering::SeqCst);
    if let Some(a) = headers.get("authorization").and_then(|v| v.to_str().ok()) {
        *st.auth_seen.write().unwrap() = Some(a.to_string());
    }
    let stream = body.get("stream").and_then(Value::as_bool).unwrap_or(false);
    if stream {
        // Pace the chunks so the generation phase lasts long enough to be a
        // meaningful decode sample (samples under 50 ms are ignored).
        let s = futures_util::stream::unfold(0u8, |step| async move {
            match step {
                0 => Some((
                    Ok::<_, std::io::Error>(bytes::Bytes::from_static(
                        b"data: {\"choices\":[{\"delta\":{\"content\":\"hi\"}}]}\n\n",
                    )),
                    1,
                )),
                1 => {
                    tokio::time::sleep(Duration::from_millis(120)).await;
                    Some((
                        Ok::<_, std::io::Error>(bytes::Bytes::from_static(
                            b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":5,\"completion_tokens\":7}}\n\n",
                        )),
                        2,
                    ))
                }
                2 => Some((
                    Ok::<_, std::io::Error>(bytes::Bytes::from_static(b"data: [DONE]\n\n")),
                    3,
                )),
                _ => None,
            }
        });
        return axum::http::Response::builder()
            .status(200)
            .header(header::CONTENT_TYPE, "text/event-stream")
            .body(Body::from_stream(s))
            .unwrap();
    }
    let body = if st.with_usage {
        json!({"id":"x","choices":[{"message":{"content":"hello"}}],"usage":{"prompt_tokens":11,"completion_tokens":13}})
    } else {
        json!({"id":"x","choices":[{"message":{"content":"hello"}}]})
    };
    Json(body).into_response()
}

async fn forbidden_if_reached() -> impl IntoResponse {
    (StatusCode::IM_A_TEAPOT, "should not be reached")
}

fn mock_router(st: Arc<MockState>) -> Router {
    Router::new()
        .route("/v1/chat/completions", post(chat))
        .route("/v1/models", get(|| async { Json(json!({"data": [{"id": "qwen"}]})) }))
        .route("/settings", get(forbidden_if_reached))
        .with_state(st)
}

async fn start_mock(with_usage: bool) -> (String, Arc<MockState>) {
    let st = Arc::new(MockState {
        hits: AtomicUsize::new(0),
        with_usage,
        auth_seen: Arc::new(RwLock::new(None)),
    });
    let app = mock_router(st.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{}", addr), st)
}

async fn start_gateway(state: GatewayState) -> (String, Arc<LiveMetrics>) {
    let live = state.live.clone();
    let app = router(state);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{}", addr), live)
}

fn gateway_for(upstream: &str, tx: std::sync::mpsc::SyncSender<RequestEvent>) -> GatewayState {
    GatewayState::new("local", upstream)
        .with_telemetry(TelemetryHandle::from_sender(tx))
        .with_internal_key(Some("internal-secret".into()))
}

async fn wait_event(rx: &Receiver<RequestEvent>) -> RequestEvent {
    for _ in 0..150 {
        if let Ok(ev) = rx.try_recv() {
            return ev;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("telemetry event not received");
}

#[tokio::test]
async fn forwards_allowed_route_and_records_upstream_usage() {
    let (upstream, mock) = start_mock(true).await;
    let (tx, rx) = sync_channel(16);
    let (gw, _live) = start_gateway(gateway_for(&upstream, tx)).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/v1/chat/completions", gw))
        .header("content-type", "application/json")
        .header("user-agent", "test-agent/1.0")
        .body(r#"{"model":"qwen3.8-flash-next","messages":[{"role":"user","content":"hi"}]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert!(resp.headers().contains_key("x-finestar-request-id"));
    let request_id = resp.headers()["x-finestar-request-id"].to_str().unwrap().to_string();
    let body: Value = serde_json::from_str(&resp.text().await.unwrap()).unwrap();
    assert_eq!(body["usage"]["completion_tokens"], 13);
    assert_eq!(mock.hits.load(Ordering::SeqCst), 1);
    assert_eq!(mock.auth_seen.read().unwrap().as_deref(), Some("Bearer internal-secret"));

    let ev = wait_event(&rx).await;
    assert_eq!(ev.request_id, request_id);
    assert_eq!(ev.source, "local");
    assert_eq!(ev.endpoint, "/v1/chat/completions");
    assert_eq!(ev.model.as_deref(), Some("qwen3.8-flash-next"));
    assert_eq!(ev.http_status, 200);
    assert_eq!(ev.outcome, "ok");
    assert_eq!(ev.prompt_tokens, Some(11));
    assert_eq!(ev.completion_tokens, Some(13));
    assert_eq!(ev.token_source.as_deref(), Some("upstream"));
    assert!(ev.ttft_ms.is_some());
    assert!(ev.client_fp.is_some());
}

#[tokio::test]
async fn streams_sse_and_extracts_usage() {
    let (upstream, _mock) = start_mock(true).await;
    let (tx, rx) = sync_channel(16);
    let (gw, live) = start_gateway(gateway_for(&upstream, tx)).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/v1/chat/completions", gw))
        .header("content-type", "application/json")
        .body(r#"{"model":"qwen3.8-flash-next","stream":true,"messages":[{"role":"user","content":"hi"}]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    assert!(resp.headers()["content-type"].to_str().unwrap().contains("text/event-stream"));
    let mut stream = resp.bytes_stream();
    let mut text = String::new();
    while let Some(chunk) = stream.next().await {
        text.push_str(&String::from_utf8_lossy(&chunk.unwrap()));
    }
    assert!(text.contains("\"content\":\"hi\""));
    assert!(text.contains("[DONE]"));

    let ev = wait_event(&rx).await;
    assert!(ev.stream);
    assert_eq!(ev.prompt_tokens, Some(5));
    assert_eq!(ev.completion_tokens, Some(7));
    assert_eq!(ev.token_source.as_deref(), Some("upstream"));
    assert_eq!(live.snapshot().active_streams, Some(0));
    assert!(live.snapshot().decode_tps.is_some());
}

#[tokio::test]
async fn estimates_tokens_when_upstream_has_no_usage() {
    let (upstream, _mock) = start_mock(false).await;
    let (tx, rx) = sync_channel(16);
    let (gw, _live) = start_gateway(gateway_for(&upstream, tx)).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/v1/chat/completions", gw))
        .header("content-type", "application/json")
        .body(r#"{"model":"m","messages":[{"role":"user","content":"hello world this is long enough"}]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let _ = resp.text().await.unwrap();
    let ev = wait_event(&rx).await;
    assert_eq!(ev.token_source.as_deref(), Some("estimated"));
    assert!(ev.prompt_tokens.unwrap() > 0);
}

#[tokio::test]
async fn blocks_admin_paths_without_contacting_upstream() {
    let (upstream, mock) = start_mock(true).await;
    let (tx, _rx) = sync_channel(16);
    let (gw, _live) = start_gateway(gateway_for(&upstream, tx)).await;
    let client = reqwest::Client::new();
    for (method, path) in [("GET", "/settings"), ("GET", "/metrics"), ("GET", "/health"), ("POST", "/unload")] {
        let req = if method == "GET" {
            client.get(format!("{}{}", gw, path))
        } else {
            client.post(format!("{}{}", gw, path))
        };
        let resp = req.send().await.unwrap();
        assert_eq!(resp.status(), 404, "{method} {path}");
        let body: Value = serde_json::from_str(&resp.text().await.unwrap()).unwrap();
        assert_eq!(body["error"]["type"], "not_found");
    }
    assert_eq!(mock.hits.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn enforces_api_key_when_enabled() {
    let (upstream, _mock) = start_mock(true).await;
    let (tx, _rx) = sync_channel(16);
    let auth = Arc::new(RwLock::new(AuthSettings {
        required: true,
        expected: Some("fsk_secret".into()),
    }));
    let state = gateway_for(&upstream, tx).with_auth(auth);
    let (gw, _live) = start_gateway(state).await;
    let client = reqwest::Client::new();
    let body = r#"{"model":"m","messages":[]}"#;
    let url = format!("{}/v1/chat/completions", gw);

    let resp = client.post(&url).header("content-type", "application/json").body(body).send().await.unwrap();
    assert_eq!(resp.status(), 401);
    let j: Value = serde_json::from_str(&resp.text().await.unwrap()).unwrap();
    assert!(j["request_id"].as_str().is_some());

    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", "Bearer wrong")
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);

    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", "Bearer fsk_secret")
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .header("x-api-key", "fsk_secret")
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
}

#[tokio::test]
async fn upstream_errors_are_forwarded_and_recorded() {
    let (upstream, _mock) = start_mock(true).await;
    let (tx, rx) = sync_channel(16);
    let (gw, _live) = start_gateway(gateway_for(&upstream, tx)).await;
    let client = reqwest::Client::new();
    let resp = client.get(format!("{}/v1/models", gw)).send().await.unwrap();
    assert_eq!(resp.status(), 200);
    let ev = wait_event(&rx).await;
    assert_eq!(ev.endpoint, "/v1/models");
    assert_eq!(ev.prompt_tokens, None);
    assert_eq!(ev.token_source, None);

    let (tx2, rx2) = sync_channel(16);
    let dead_state = gateway_for("http://127.0.0.1:9", tx2);
    let (gw_dead, _) = start_gateway(dead_state).await;
    let resp = client
        .post(format!("{}/v1/chat/completions", gw_dead))
        .header("content-type", "application/json")
        .body(r#"{"model":"m","messages":[]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 502);
    let ev = wait_event(&rx2).await;
    assert_eq!(ev.http_status, 502);
    assert_eq!(ev.error_class.as_deref(), Some("upstream_unavailable"));
}

#[tokio::test]
async fn cors_preflight_returns_no_content() {
    let (upstream, _mock) = start_mock(true).await;
    let (tx, _rx) = sync_channel(4);
    let (gw, _live) = start_gateway(gateway_for(&upstream, tx)).await;
    let client = reqwest::Client::new();
    let resp = client
        .request(reqwest::Method::OPTIONS, format!("{}/v1/chat/completions", gw))
        .header("origin", "http://localhost:3000")
        .header("access-control-request-method", "POST")
        .header("access-control-request-headers", "authorization, content-type")
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 204);
    assert_eq!(resp.headers().get("access-control-allow-origin").unwrap(), "*");
    assert_eq!(resp.headers().get("access-control-allow-headers").unwrap(), "*");
}

#[tokio::test]
async fn retries_without_internal_key_on_upstream_403_and_forwards_client_headers() {
    let app = Router::new()
        .route(
            "/v1/chat/completions",
            post(|headers: axum::http::HeaderMap, Json(_body): Json<Value>| async move {
                if headers.contains_key("authorization") {
                    return (StatusCode::FORBIDDEN, Json(json!({"error": "forbidden"}))).into_response();
                }
                (StatusCode::OK, Json(json!({"ok": true}))).into_response()
            }),
        )
        .route(
            "/v1/messages",
            post(|headers: axum::http::HeaderMap, Json(_body): Json<Value>| async move {
                if headers.get("anthropic-version").and_then(|v| v.to_str().ok()) != Some("2023-06-01") {
                    return (StatusCode::BAD_REQUEST, Json(json!({"error": "missing version"}))).into_response();
                }
                (StatusCode::OK, Json(json!({"ok": true}))).into_response()
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    let (tx, _rx) = sync_channel(8);
    let (gw, _live) = start_gateway(gateway_for(&format!("http://{}", addr), tx)).await;
    let client = reqwest::Client::new();
    let resp = client
        .post(format!("{}/v1/chat/completions", gw))
        .header("content-type", "application/json")
        .body(r#"{"model":"m","messages":[]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let resp = client
        .post(format!("{}/v1/messages", gw))
        .header("content-type", "application/json")
        .header("anthropic-version", "2023-06-01")
        .body(r#"{"model":"m","messages":[]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
}
