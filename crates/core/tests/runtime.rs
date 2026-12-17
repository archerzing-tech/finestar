#![cfg(unix)]
use axum::routing::{get, post};
use axum::{Json, Router};
use finestar_core::config::AppConfig;
use finestar_core::runtime::{AppPaths, AppRuntime};
use serde_json::{json, Value};
use std::os::unix::fs::PermissionsExt;

fn temp_root(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("finestar-runtime-{}-{}", tag, std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn fake_strata(dir: &std::path::Path) -> String {
    let path = dir.join("fake-strata.sh");
    std::fs::write(
        &path,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'strata 0.2.32'; exit 0; fi\nif [ \"$1\" = \"fail\" ]; then echo 'boom' >&2; exit 3; fi\nsleep 60\n",
    )
    .unwrap();
    let mut perms = std::fs::metadata(&path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&path, perms).unwrap();
    path.to_string_lossy().to_string()
}

async fn chat(Json(_body): Json<Value>) -> Json<Value> {
    Json(json!({"id":"x","choices":[{"message":{"content":"hi"}}],"usage":{"prompt_tokens":3,"completion_tokens":4}}))
}

async fn mock_upstream() -> String {
    let app = Router::new()
        .route("/health", get(|| async { Json(json!({"ok": true})) }))
        .route("/v1/chat/completions", post(chat));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{}", addr)
}

fn free_port() -> u16 {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

fn profile_file(dir: &std::path::Path) -> String {
    let path = dir.join("profile.json");
    std::fs::write(&path, "{}").unwrap();
    path.to_string_lossy().to_string()
}

#[tokio::test]
async fn starts_proxies_and_stops_service() {
    let root = temp_root("happy");
    let upstream = mock_upstream().await;
    let port = free_port();
    let strata = fake_strata(&root);
    let paths = AppPaths::under(&root);
    let cfg = AppConfig {
        local_port: port,
        remote_ingress_port: free_port(),
        upstream_url: upstream,
        model_name: "qwen3.8-flash-next".into(),
        model_path: "/models/qwen.gguf".into(),
        model_profile: profile_file(&root),
        strata_bin: strata,
        startup_timeout_secs: 5,
        tailscale_bin: "/definitely/not/tailscale".into(),
        ..Default::default()
    };
    std::fs::write(paths.config_path.clone(), serde_json::to_vec(&cfg).unwrap()).unwrap();
    let runtime = AppRuntime::bootstrap(paths).unwrap();
    assert_eq!(runtime.snapshot().state, "unprepared");

    let started = runtime.start_service().await.unwrap();
    assert_eq!(started.state, "available");
    assert_eq!(started.model_name, "qwen3.8-flash-next");
    assert!(started.live.is_some());
    assert!(started.local_base_url.ends_with(&format!("127.0.0.1:{}/v1", port)));

    let client = reqwest::Client::new();
    let resp = client
        .post(format!("http://127.0.0.1:{}/v1/chat/completions", port))
        .header("content-type", "application/json")
        .body(r#"{"model":"qwen3.8-flash-next","messages":[{"role":"user","content":"hi"}]}"#)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let _ = resp.text().await.unwrap();
    for _ in 0..100 {
        if runtime.stats("today").unwrap().requests >= 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let stats = runtime.stats("today").unwrap();
    assert_eq!(stats.requests, 1);
    assert_eq!(stats.completion_tokens, 4);
    assert_eq!(runtime.snapshot().recent_requests.len(), 1);

    let stopped = runtime.stop_service().await.unwrap();
    assert_eq!(stopped.state, "stopped");
    assert!(stopped.live.is_none());
    assert!(client
        .post(format!("http://127.0.0.1:{}/v1/chat/completions", port))
        .header("content-type", "application/json")
        .body("{}")
        .send()
        .await
        .is_err());

    let again = runtime.start_service().await.unwrap();
    assert_eq!(again.state, "available");
    runtime.stop_service().await.unwrap();
}

#[tokio::test]
async fn fails_cleanly_without_model_or_strata() {
    let root = temp_root("fail");
    let paths = AppPaths::under(&root);
    let runtime = AppRuntime::bootstrap(paths).unwrap();
    let err = runtime.start_service().await.unwrap_err();
    assert!(err.contains("模型"));
    assert_eq!(runtime.snapshot().state, "unprepared");

    let mut cfg = runtime.config();
    cfg.model_path = "/models/qwen.gguf".into();
    cfg.model_profile = profile_file(&root);
    cfg.strata_bin = "/definitely/not/strata".into();
    runtime.update_config(cfg).unwrap();
    let snap = runtime.snapshot();
    assert_eq!(snap.state, "unprepared");
    let err = runtime.start_service().await.unwrap_err();
    assert!(err.contains("Strata"));
    let snap = runtime.snapshot();
    assert_eq!(snap.state, "unavailable");
    assert!(snap.error.is_some());
}

#[tokio::test]
async fn api_key_toggle_protects_gateway() {
    let root = temp_root("apikey");
    let upstream = mock_upstream().await;
    let port = free_port();
    let strata = fake_strata(&root);
    let paths = AppPaths::under(&root);
    let cfg = AppConfig {
        local_port: port,
        remote_ingress_port: free_port(),
        upstream_url: upstream.clone(),
        model_path: "/models/qwen.gguf".into(),
        model_profile: profile_file(&root),
        strata_bin: strata,
        startup_timeout_secs: 5,
        ..Default::default()
    };
    std::fs::write(paths.config_path.clone(), serde_json::to_vec(&cfg).unwrap()).unwrap();
    let runtime = AppRuntime::bootstrap(paths).unwrap();
    runtime.start_service().await.unwrap();

    let snap = runtime.set_api_key(true).unwrap();
    assert!(snap.api_key_required);
    let key = runtime.raw_api_key().unwrap();
    assert!(key.starts_with("fsk_"));

    let client = reqwest::Client::new();
    let url = format!("http://127.0.0.1:{}/v1/chat/completions", port);
    let body = r#"{"model":"m","messages":[]}"#;
    let resp = client.post(&url).header("content-type", "application/json").body(body).send().await.unwrap();
    assert_eq!(resp.status(), 401);
    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", key))
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let rotated = runtime.rotate_api_key().unwrap();
    assert_ne!(rotated, key);
    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {}", key))
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 401);
    let resp = client
        .post(&url)
        .header("content-type", "application/json")
        .header("x-api-key", rotated)
        .body(body)
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);

    let snap = runtime.set_api_key(false).unwrap();
    assert!(!snap.api_key_required);
    assert!(snap.api_key_preview.is_none());
    let resp = client.post(&url).header("content-type", "application/json").body(body).send().await.unwrap();
    assert_eq!(resp.status(), 200);

    runtime.stop_service().await.unwrap();
}

#[tokio::test]
async fn starts_gguf_with_llama_cpp() {
    let root = temp_root("llama");
    let upstream = mock_upstream().await;
    let port = free_port();
    let bin = root.join("fake-llama-server.sh");
    std::fs::write(
        &bin,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo 'version: 1.0.0'; exit 0; fi\nsleep 60\n",
    )
    .unwrap();
    let mut perms = std::fs::metadata(&bin).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&bin, perms).unwrap();
    let model = root.join("tiny-Q4_K_M.gguf");
    std::fs::write(&model, b"gguf").unwrap();
    let paths = AppPaths::under(&root);
    let cfg = AppConfig {
        local_port: port,
        remote_ingress_port: free_port(),
        upstream_url: upstream,
        model_name: "tiny".into(),
        model_path: model.to_string_lossy().to_string(),
        llama_bin: bin.to_string_lossy().to_string(),
        startup_timeout_secs: 5,
        tailscale_bin: "/definitely/not/tailscale".into(),
        ..Default::default()
    };
    std::fs::write(paths.config_path.clone(), serde_json::to_vec(&cfg).unwrap()).unwrap();
    let runtime = AppRuntime::bootstrap(paths).unwrap();
    let started = runtime.start_service().await.unwrap();
    assert_eq!(started.state, "available");
    runtime.stop_service().await.unwrap();
}

#[tokio::test]
async fn remote_toggle_without_tailscale_reports_error_and_keeps_off() {
    let root = temp_root("remote");
    let paths = AppPaths::under(&root);
    let mut cfg = AppConfig::default();
    cfg.tailscale_bin = "/definitely/not/tailscale".into();
    std::fs::write(paths.config_path.clone(), serde_json::to_vec(&cfg).unwrap()).unwrap();
    let runtime = AppRuntime::bootstrap(paths).unwrap();
    let err = runtime.set_remote_enabled(true).await.unwrap_err();
    assert!(!err.is_empty());
    let snap = runtime.snapshot();
    assert!(!snap.remote.enabled);
    assert!(snap.remote.state == "unavailable" || snap.remote.state == "off");
    assert!(!runtime.config().remote_enabled);
}
