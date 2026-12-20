use crate::auth::{authorize, AuthDecision};
use crate::live::LiveMetrics;
use crate::media::{MediaJobRow, MediaRecipe, MediaService};
use crate::routes::{match_route, UpstreamRoute};
use crate::telemetry::{RequestEvent, TelemetryHandle};
use axum::body::{to_bytes, Body};
use axum::extract::{Request, State};
use axum::middleware::{self, Next};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Router;
use bytes::Bytes;
use chrono::Utc;
use futures_util::StreamExt;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

const MAX_BODY_BYTES: usize = 32 * 1024 * 1024;
const MAX_JSON_CAPTURE: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct AuthSettings {
    pub required: bool,
    pub expected: Option<String>,
}

#[derive(Clone)]
pub struct GatewayState {
    pub source: &'static str,
    pub upstream_base: String,
    pub internal_key: Option<String>,
    pub auth: Arc<RwLock<AuthSettings>>,
    pub http: reqwest::Client,
    pub telemetry: Option<TelemetryHandle>,
    pub live: Arc<LiveMetrics>,
    /// True while the upstream model is still starting; requests wait for it instead of returning 502.
    pub upstream_loading: Option<Arc<AtomicBool>>,
    /// Native media workspace; serves the remote `/v1/media/*` whitelist without Strata.
    pub media: Option<Arc<MediaService>>,
}

impl GatewayState {
    pub fn new(source: &'static str, upstream_base: impl Into<String>) -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(5))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            source,
            upstream_base: upstream_base.into(),
            internal_key: None,
            auth: Arc::new(RwLock::new(AuthSettings { required: false, expected: None })),
            http,
            telemetry: None,
            live: Arc::new(LiveMetrics::new()),
            upstream_loading: None,
            media: None,
        }
    }

    pub fn with_media(mut self, media: Arc<MediaService>) -> Self {
        self.media = Some(media);
        self
    }

    pub fn with_upstream_loading(mut self, loading: Arc<AtomicBool>) -> Self {
        self.upstream_loading = Some(loading);
        self
    }

    pub fn with_telemetry(mut self, telemetry: TelemetryHandle) -> Self {
        self.telemetry = Some(telemetry);
        self
    }

    pub fn with_auth(mut self, auth: Arc<RwLock<AuthSettings>>) -> Self {
        self.auth = auth;
        self
    }

    pub fn with_internal_key(mut self, key: Option<String>) -> Self {
        self.internal_key = key;
        self
    }

    pub fn with_live(mut self, live: Arc<LiveMetrics>) -> Self {
        self.live = live;
        self
    }
}

pub fn router(state: GatewayState) -> Router {
    Router::new()
        .fallback(handle_request)
        .layer(middleware::from_fn(cors))
        .with_state(state)
}

async fn cors(req: Request, next: Next) -> Response {
    let mut resp = if req.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let h = resp.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, OPTIONS"));
    h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("*"));
    h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    resp
}

const SKIP_REQUEST_HEADERS: &[&str] = &[
    "host",
    "content-length",
    "connection",
    "transfer-encoding",
    "upgrade",
    "authorization",
    "x-api-key",
    "cookie",
    "proxy-connection",
    "keep-alive",
    "te",
    "trailer",
    "accept-encoding",
];

async fn send_upstream(
    state: &GatewayState,
    method: &Method,
    url: &str,
    headers: &HeaderMap,
    body: &Bytes,
    with_internal_key: bool,
) -> Result<reqwest::Response, reqwest::Error> {
    let mut builder = state.http.request(method.clone(), url);
    for (name, value) in headers.iter() {
        if SKIP_REQUEST_HEADERS.contains(&name.as_str()) {
            continue;
        }
        builder = builder.header(name, value);
    }
    if with_internal_key {
        if let Some(internal) = &state.internal_key {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {}", internal));
        }
    }
    builder.body(body.clone()).send().await
}

fn gen_request_id() -> String {
    let mut buf = [0u8; 8];
    use rand::RngCore;
    rand::thread_rng().fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{:02x}", b)).collect()
}

fn client_fingerprint(user_agent: Option<&str>) -> Option<String> {
    let ua = user_agent?;
    let mut hasher = Sha256::new();
    hasher.update(ua.as_bytes());
    let digest = hasher.finalize();
    Some(digest[..4].iter().map(|b| format!("{:02x}", b)).collect())
}

pub fn error_json(status: StatusCode, kind: &str, message: &str, request_id: &str) -> Response {
    let body = json!({
        "error": { "type": kind, "message": message },
        "request_id": request_id
    })
    .to_string();
    let mut resp = (status, [(header::CONTENT_TYPE, "application/json")], body).into_response();
    if let Ok(v) = HeaderValue::from_str(request_id) {
        resp.headers_mut().insert("x-finestar-request-id", v);
    }
    resp
}

#[allow(clippy::too_many_arguments)]
fn record_simple(
    state: &GatewayState,
    request_id: &str,
    started_wall_ms: i64,
    started: Instant,
    endpoint: &str,
    status: i64,
    outcome: &str,
    bytes_in: i64,
    error_class: Option<&str>,
) {
    let now_ms = Utc::now().timestamp_millis();
    let duration_ms = started.elapsed().as_secs_f64() * 1000.0;
    let ev = RequestEvent {
        request_id: request_id.to_string(),
        started_at_ms: started_wall_ms,
        ended_at_ms: now_ms,
        source: state.source.to_string(),
        endpoint: endpoint.to_string(),
        model: None,
        http_status: status,
        outcome: outcome.to_string(),
        stream: false,
        bytes_in,
        bytes_out: 0,
        prompt_tokens: None,
        completion_tokens: None,
        token_source: None,
        ttft_ms: None,
        duration_ms,
        decode_tps: None,
        client_fp: None,
        error_class: error_class.map(String::from),
    };
    if let Some(tx) = &state.telemetry {
        tx.record(ev);
    }
}

async fn handle_request(State(state): State<GatewayState>, req: Request) -> Response {
    let request_id = gen_request_id();
    let started_wall_ms = Utc::now().timestamp_millis();
    let started = Instant::now();
    let method = req.method().clone();
    let raw_path = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| req.uri().path().to_string());

    let Some(route) = match_route(method.as_str(), &raw_path) else {
        return error_json(StatusCode::NOT_FOUND, "not_found", "route is not allowed", &request_id);
    };
    let endpoint_path = raw_path.split('?').next().unwrap_or("/").to_string();
    // Count the request as in-flight immediately, so concurrency is visible
    // while upstream is still prefilling (before response headers arrive).
    let mut active = ActiveGuard::start(&state.live);

    let headers = req.headers().clone();
    let auth_header = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok());
    let x_api_key = headers.get("x-api-key").and_then(|v| v.to_str().ok());
    let (required, expected) = {
        let guard = state.auth.read().unwrap_or_else(|e| e.into_inner());
        (guard.required, guard.expected.clone())
    };
    if authorize(required, expected.as_deref(), auth_header, x_api_key) == AuthDecision::Unauthorized {
        record_simple(
            &state,
            &request_id,
            started_wall_ms,
            started,
            &endpoint_path,
            401,
            "error",
            0,
            Some("unauthorized"),
        );
        return error_json(StatusCode::UNAUTHORIZED, "unauthorized", "missing or invalid API key", &request_id);
    }

    if route.is_media() {
        return handle_media(
            state,
            route,
            method,
            raw_path,
            req,
            request_id,
            started_wall_ms,
            started,
            endpoint_path,
        )
        .await;
    }

    let body = match to_bytes(req.into_body(), MAX_BODY_BYTES).await {
        Ok(b) => b,
        Err(_) => {
            record_simple(
                &state,
                &request_id,
                started_wall_ms,
                started,
                &endpoint_path,
                413,
                "error",
                0,
                Some("payload_too_large"),
            );
            return error_json(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large", "request body too large", &request_id);
        }
    };
    let bytes_in = body.len() as i64;
    let client_fp = client_fingerprint(headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()));
    let model = if !body.is_empty() {
        serde_json::from_slice::<Value>(&body)
            .ok()
            .and_then(|v| v.get("model").and_then(Value::as_str).map(String::from))
    } else {
        None
    };

    let url = format!("{}{}", state.upstream_base.trim_end_matches('/'), raw_path);
    let mut upstream = match send_upstream(&state, &method, &url, &headers, &body, state.internal_key.is_some()).await {
        Ok(r) => r,
        Err(_) => {
            // During startup the model is still loading on the upstream port. Wait for it
            // instead of returning 502 to clients that connect as soon as the port is open.
            let mut retried = None;
            if let Some(loading) = &state.upstream_loading {
                let deadline = Instant::now() + Duration::from_secs(300);
                while loading.load(Ordering::Relaxed) && Instant::now() < deadline {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    if let Ok(r) = send_upstream(&state, &method, &url, &headers, &body, state.internal_key.is_some()).await {
                        retried = Some(r);
                        break;
                    }
                }
            }
            match retried {
                Some(r) => r,
                None => {
                    record_simple(
                        &state,
                        &request_id,
                        started_wall_ms,
                        started,
                        &endpoint_path,
                        502,
                        "error",
                        bytes_in,
                        Some("upstream_unavailable"),
                    );
                    return error_json(StatusCode::BAD_GATEWAY, "upstream_unavailable", "upstream service is not reachable", &request_id);
                }
            }
        }
    };
    if state.internal_key.is_some() && matches!(upstream.status().as_u16(), 401 | 403) {
        if let Ok(retry) = send_upstream(&state, &method, &url, &headers, &body, false).await {
            upstream = retry;
        }
    }

    let upstream_status = upstream.status().as_u16() as i64;
    let status_code = StatusCode::from_u16(upstream_status as u16).unwrap_or(StatusCode::BAD_GATEWAY);
    let content_type = upstream.headers().get(header::CONTENT_TYPE).cloned();
    let is_sse = content_type
        .as_ref()
        .and_then(|v| v.to_str().ok())
        .map(|v| v.to_ascii_lowercase().contains("text/event-stream"))
        .unwrap_or(false);
    let stream_requested = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|v| v.get("stream").and_then(Value::as_bool))
        .unwrap_or(false);

    // The metering stream now owns the in-flight count via `request_finished`.
    active.disarm();
    let meter = Meter {
        state: state.clone(),
        request_id: request_id.clone(),
        started_wall_ms,
        started,
        ttft_ms: None,
        endpoint: endpoint_path,
        model,
        http_status: upstream_status,
        is_sse,
        stream_requested,
        is_inference: route.is_inference(),
        bytes_in,
        bytes_out: 0,
        client_fp,
        scanner: UsageScanner::default(),
        json_buf: Vec::new(),
        finalized: false,
    };

    let byte_stream = Box::pin(upstream.bytes_stream());
    let metered = futures_util::stream::unfold(Some((byte_stream, meter)), |state| async move {
        let (mut stream, mut meter) = state?;
        match stream.next().await {
            Some(Ok(chunk)) => {
                meter.on_chunk(&chunk);
                Some((Ok::<Bytes, std::io::Error>(chunk), Some((stream, meter))))
            }
            Some(Err(_)) => {
                meter.finalize("error", Some(502), Some("upstream_stream_error"));
                let err = std::io::Error::new(std::io::ErrorKind::Other, "upstream stream error");
                Some((Err(err), None))
            }
            None => {
                let outcome = if meter.http_status >= 400 { "error" } else { "ok" };
                meter.finalize(outcome, None, None);
                None
            }
        }
    });

    let mut response = Response::builder().status(status_code);
    if let Some(ct) = content_type {
        response = response.header(header::CONTENT_TYPE, ct);
    }
    if is_sse {
        response = response
            .header(header::CACHE_CONTROL, "no-cache")
            .header("x-accel-buffering", "no");
    }
    if let Ok(v) = HeaderValue::from_str(&request_id) {
        response = response.header("x-finestar-request-id", v);
    }
    match response.body(Body::from_stream(metered)) {
        Ok(resp) => resp,
        Err(_) => error_json(StatusCode::INTERNAL_SERVER_ERROR, "internal_error", "failed to build response", &request_id),
    }
}

#[derive(Default)]
struct UsageScanner {
    buf: Vec<u8>,
    prompt: Option<i64>,
    completion: Option<i64>,
}

impl UsageScanner {
    fn feed(&mut self, chunk: &[u8]) {
        self.buf.extend_from_slice(chunk);
        while let Some(pos) = self.buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = self.buf.drain(..=pos).collect();
            self.on_line(&line);
        }
        if self.buf.len() > 1_000_000 {
            self.buf.clear();
        }
    }

    fn on_line(&mut self, line: &[u8]) {
        let text = String::from_utf8_lossy(line);
        let text = text.trim();
        let payload = text.strip_prefix("data:").map(str::trim).unwrap_or(text);
        if payload.is_empty() || payload == "[DONE]" {
            return;
        }
        if let Ok(v) = serde_json::from_str::<Value>(payload) {
            self.absorb(&v);
        }
    }

    fn absorb_usage(&mut self, usage: &Value) {
        if let Some(p) = usage.get("prompt_tokens").and_then(Value::as_i64) {
            self.prompt = Some(p);
        }
        if let Some(c) = usage.get("completion_tokens").and_then(Value::as_i64) {
            self.completion = Some(c);
        }
        if let Some(p) = usage.get("input_tokens").and_then(Value::as_i64) {
            self.prompt = Some(p);
        }
        if let Some(c) = usage.get("output_tokens").and_then(Value::as_i64) {
            if c > 0 || self.completion.is_none() {
                self.completion = Some(c);
            }
        }
    }

    fn absorb(&mut self, v: &Value) {
        if let Some(u) = v.get("usage") {
            self.absorb_usage(u);
        }
        if let Some(u) = v.get("message").and_then(|m| m.get("usage")) {
            self.absorb_usage(u);
        }
    }
}

struct ActiveGuard {
    live: Arc<LiveMetrics>,
    armed: bool,
}

impl ActiveGuard {
    fn start(live: &Arc<LiveMetrics>) -> Self {
        live.request_started();
        Self {
            live: live.clone(),
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for ActiveGuard {
    fn drop(&mut self) {
        if self.armed {
            self.live.request_ended();
        }
    }
}

struct Meter {
    state: GatewayState,
    request_id: String,
    started_wall_ms: i64,
    started: Instant,
    ttft_ms: Option<f64>,
    endpoint: String,
    model: Option<String>,
    http_status: i64,
    is_sse: bool,
    stream_requested: bool,
    is_inference: bool,
    bytes_in: i64,
    bytes_out: i64,
    client_fp: Option<String>,
    scanner: UsageScanner,
    json_buf: Vec<u8>,
    finalized: bool,
}

impl Meter {
    fn on_chunk(&mut self, chunk: &Bytes) {
        if chunk.is_empty() {
            return;
        }
        if self.ttft_ms.is_none() {
            self.ttft_ms = Some(self.started.elapsed().as_secs_f64() * 1000.0);
        }
        self.bytes_out += chunk.len() as i64;
        if self.is_sse {
            self.scanner.feed(chunk);
        } else if self.json_buf.len() < MAX_JSON_CAPTURE {
            self.json_buf.extend_from_slice(chunk);
        }
    }

    fn finalize(&mut self, outcome: &str, status_override: Option<i64>, error_class: Option<&str>) {
        if self.finalized {
            return;
        }
        self.finalized = true;
        if let Some(s) = status_override {
            if self.http_status < 400 || s == 499 {
                self.http_status = s;
            }
        }
        let duration_ms = self.started.elapsed().as_secs_f64() * 1000.0;
        let mut prompt = self.scanner.prompt;
        let mut completion = self.scanner.completion;
        if !self.is_sse && !self.json_buf.is_empty() {
            if let Ok(v) = serde_json::from_slice::<Value>(&self.json_buf) {
                let mut tmp = UsageScanner::default();
                tmp.absorb(&v);
                if prompt.is_none() {
                    prompt = tmp.prompt;
                }
                if completion.is_none() {
                    completion = tmp.completion;
                }
            }
        }
        let mut token_source: Option<String> = None;
        if self.is_inference {
            let mut estimated = false;
            if prompt.is_none() {
                prompt = Some((self.bytes_in / 4).max(1));
                estimated = true;
            }
            if completion.is_none() {
                completion = Some((self.bytes_out / 4).max(0));
                estimated = true;
            }
            token_source = Some(if estimated { "estimated" } else { "upstream" }.to_string());
        } else {
            prompt = None;
            completion = None;
        }
        let ttft = self.ttft_ms;
        let decode_ms = match (completion, ttft) {
            (Some(c), Some(t)) if c > 0 && duration_ms - t > 50.0 => Some(duration_ms - t),
            _ => None,
        };
        let decode_tps = match (completion, decode_ms) {
            (Some(c), Some(d)) => Some(c as f64 / (d / 1000.0)),
            _ => None,
        };
        let outcome_final = if self.http_status >= 400 && outcome == "ok" {
            "error"
        } else {
            outcome
        };
        let error_class_final = error_class.map(String::from).or_else(|| {
            if self.http_status >= 400 {
                Some(
                    match self.http_status {
                        401 => "unauthorized",
                        400..=499 => "client_error",
                        _ => "upstream_error",
                    }
                    .to_string(),
                )
            } else {
                None
            }
        });
        self.state
            .live
            .request_finished(completion.unwrap_or(0).max(0) as u32, ttft, decode_ms);
        let ev = RequestEvent {
            request_id: self.request_id.clone(),
            started_at_ms: self.started_wall_ms,
            ended_at_ms: Utc::now().timestamp_millis(),
            source: self.state.source.to_string(),
            endpoint: self.endpoint.clone(),
            model: self.model.clone(),
            http_status: self.http_status,
            outcome: outcome_final.to_string(),
            stream: self.is_sse || self.stream_requested,
            bytes_in: self.bytes_in,
            bytes_out: self.bytes_out,
            prompt_tokens: prompt,
            completion_tokens: completion,
            token_source,
            ttft_ms: ttft,
            duration_ms,
            decode_tps,
            client_fp: self.client_fp.clone(),
            error_class: error_class_final,
        };
        if let Some(tx) = &self.state.telemetry {
            tx.record(ev);
        }
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        if !self.finalized {
            self.finalize("canceled", Some(499), Some("client_disconnected"));
        }
    }
}

fn media_json(status: StatusCode, mut body: Value, request_id: &str) -> Response {
    if let Some(obj) = body.as_object_mut() {
        obj.entry("request_id").or_insert_with(|| Value::String(request_id.to_string()));
    }
    let mut resp = (status, [(header::CONTENT_TYPE, "application/json")], body.to_string()).into_response();
    if let Ok(v) = HeaderValue::from_str(request_id) {
        resp.headers_mut().insert("x-finestar-request-id", v);
    }
    resp
}

fn media_error(status: StatusCode, code: &str, message: &str, request_id: &str) -> Response {
    error_json(status, code, message, request_id)
}

fn remote_job_json(row: &MediaJobRow) -> Value {
    let output = if row.status == "succeeded" {
        row.output_path.as_ref().map(|p| {
            let kind = if matches!(row.kind.as_str(), "video" | "swap") { "video" } else { "image" };
            serde_json::json!({
                "kind": kind,
                "bytes": std::fs::metadata(p).ok().map(|m| m.len()),
                "content_url": format!("/v1/media/jobs/{}/content", row.id),
            })
        })
    } else {
        None
    };
    serde_json::json!({
        "id": row.id,
        "object": "media.job",
        "kind": row.kind,
        "status": row.status,
        "phase": row.phase,
        "progress": row.progress,
        "waiting_reason": row.waiting_reason,
        "created_at": row.created_at,
        "started_at": row.started_at,
        "finished_at": row.finished_at,
        "elapsed_ms": row.elapsed_ms,
        "error_code": row.error_code,
        "error_detail": row.error_detail,
        "output": output,
    })
}

fn mime_for_filename(name: &str) -> Option<(&'static str, &'static str)> {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    match ext.as_str() {
        "png" => Some(("png", "image/png")),
        "jpg" | "jpeg" => Some(("jpg", "image/jpeg")),
        "webp" => Some(("webp", "image/webp")),
        "mp4" => Some(("mp4", "video/mp4")),
        "mov" => Some(("mov", "video/quicktime")),
        "webm" => Some(("webm", "video/webm")),
        "wav" => Some(("wav", "audio/wav")),
        "mp3" => Some(("mp3", "audio/mpeg")),
        "flac" => Some(("flac", "audio/flac")),
        _ => None,
    }
}

async fn handle_media(
    state: GatewayState,
    route: UpstreamRoute,
    method: Method,
    raw_path: String,
    req: Request,
    request_id: String,
    started_wall_ms: i64,
    started: Instant,
    endpoint_path: String,
) -> Response {
    let Some(media) = state.media.clone() else {
        return error_json(StatusCode::SERVICE_UNAVAILABLE, "media_unavailable", "media workspace is not available", &request_id);
    };
    let settings = media.settings();
    let upload_limit = settings.upload_max_mb.max(1).saturating_mul(1024 * 1024) as usize;
    let body_limit = if route == UpstreamRoute::MediaUpload { upload_limit } else { 4 * 1024 * 1024 };
    let body = match to_bytes(req.into_body(), body_limit).await {
        Ok(b) => b,
        Err(_) => {
            record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 413, "error", 0, Some("payload_too_large"));
            return error_json(StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large", "request body too large", &request_id);
        }
    };
    let bytes_in = body.len() as i64;
    let path_only = raw_path.split('?').next().unwrap_or("/").to_string();
    let query = raw_path.split_once('?').map(|(_, q)| q).unwrap_or("");
    let source = state.source;
    let is_remote = source != "local";

    let resp = match route {
        UpstreamRoute::MediaModels => {
            let root = media.models_dir();
            let mut models = Vec::new();
            for sub in [
                "diffusion_models",
                "text_encoders",
                "vae",
                "loras",
                "vae_approx",
                "model_patches",
                "refmods",
            ] {
                let dir = root.join(sub);
                let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if name.to_ascii_lowercase().ends_with(".safetensors") {
                        models.push(serde_json::json!({"filename": name, "role": sub, "ready": true}));
                    }
                }
            }
            models.sort_by(|a, b| a["filename"].as_str().cmp(&b["filename"].as_str()));
            media_json(StatusCode::OK, json!({ "object": "list", "models_root": root.to_string_lossy(), "models_root_exists": root.is_dir(), "models": models }), &request_id)
        }
        UpstreamRoute::MediaUpload => {
            let name = query
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .find(|(k, _)| *k == "name")
                .map(|(_, v)| v.replace("%20", " "))
                .unwrap_or_default();
            let Some((_, mime)) = mime_for_filename(&name) else {
                let resp = media_error(StatusCode::UNSUPPORTED_MEDIA_TYPE, "invalid_type", "unsupported file type", &request_id);
                record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 415, "error", bytes_in, Some("invalid_type"));
                return resp;
            };
            match media.save_asset(&name, mime, &body, source) {
                Ok(row) => media_json(StatusCode::OK, json!({"object": "media.asset", "id": row.id, "filename": row.filename, "mime": row.mime, "bytes": row.bytes}), &request_id),
                Err(e) => media_error(StatusCode::BAD_REQUEST, "invalid_request", &e, &request_id),
            }
        }
        UpstreamRoute::MediaAsset => {
            let id = path_only.trim_start_matches("/v1/media/assets/").to_string();
            match media.store.get_asset(&id) {
                Ok(Some(row)) if row.source == source || row.source != "local" => {
                    media_json(StatusCode::OK, json!({"object": "media.asset", "id": row.id, "filename": row.filename, "mime": row.mime, "bytes": row.bytes, "created_at": row.created_at}), &request_id)
                }
                _ => media_error(StatusCode::NOT_FOUND, "not_found", "asset not found", &request_id),
            }
        }
        UpstreamRoute::MediaJobs if method == Method::POST => {
            let parsed: Value = match serde_json::from_slice(&body) {
                Ok(v) => v,
                Err(_) => {
                    record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 400, "error", bytes_in, Some("invalid_json"));
                    return media_error(StatusCode::BAD_REQUEST, "invalid_request", "body must be JSON", &request_id);
                }
            };
            let Some(recipe_value) = parsed.get("recipe") else {
                record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 400, "error", bytes_in, Some("invalid_request"));
                return media_error(StatusCode::BAD_REQUEST, "invalid_request", "missing recipe", &request_id);
            };
            let mut recipe: MediaRecipe = match serde_json::from_value(recipe_value.clone()) {
                Ok(r) => r,
                Err(e) => {
                    record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 400, "error", bytes_in, Some("invalid_request"));
                    return media_error(StatusCode::BAD_REQUEST, "invalid_request", &format!("invalid recipe: {e}"), &request_id);
                }
            };
            if is_remote && recipe.refs.iter().any(|r| r.path.as_deref().map(|p| !p.trim().is_empty()).unwrap_or(false)) {
                record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 400, "error", bytes_in, Some("invalid_ref"));
                return media_error(StatusCode::BAD_REQUEST, "invalid_ref", "remote recipes must reference uploaded assets by asset_id", &request_id);
            }
            if let Err(e) = media.resolve_submission_refs(&mut recipe) {
                record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 400, "error", bytes_in, Some("invalid_ref"));
                return media_error(StatusCode::BAD_REQUEST, "invalid_ref", &e, &request_id);
            }
            let issues = media.preflight(&recipe);
            if issues.iter().any(|i| i.level == "error") {
                let mut resp = media_json(StatusCode::UNPROCESSABLE_ENTITY, json!({"ok": false, "code": "preflight_failed", "error": "preflight failed", "issues": issues}), &request_id);
                let _ = &mut resp;
                record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 422, "error", bytes_in, Some("preflight_failed"));
                return resp;
            }
            match media.submit_remote(recipe, source) {
                Ok(job) => media_json(StatusCode::OK, remote_job_json(&job), &request_id),
                Err(crate::media::SubmitError::Storage(code)) if code == "remote_queue_full" => {
                    record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 429, "error", bytes_in, Some("remote_queue_full"));
                    return media_error(StatusCode::TOO_MANY_REQUESTS, "remote_queue_full", "too many queued remote media jobs", &request_id);
                }
                Err(_) => media_error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "failed to queue job", &request_id),
            }
        }
        UpstreamRoute::MediaJobs => {
            let limit = query
                .split('&')
                .filter_map(|kv| kv.split_once('='))
                .find(|(k, _)| *k == "limit")
                .and_then(|(_, v)| v.parse::<usize>().ok())
                .unwrap_or(50)
                .clamp(1, 100);
            let rows = media.store.list_jobs(None, 500).unwrap_or_default();
            let data: Vec<Value> = rows
                .iter()
                .filter(|r| r.source != "local")
                .take(limit)
                .map(remote_job_json)
                .collect();
            media_json(StatusCode::OK, json!({"object": "list", "data": data}), &request_id)
        }
        UpstreamRoute::MediaJob => {
            let id = path_only.trim_start_matches("/v1/media/jobs/").to_string();
            match media.store.get_job(&id) {
                Ok(Some(row)) if row.source != "local" => media_json(StatusCode::OK, remote_job_json(&row), &request_id),
                _ => media_error(StatusCode::NOT_FOUND, "not_found", "job not found", &request_id),
            }
        }
        UpstreamRoute::MediaJobCancel => {
            let id = path_only
                .trim_start_matches("/v1/media/jobs/")
                .trim_end_matches("/cancel")
                .to_string();
            let visible = media.store.get_job(&id).ok().flatten().map(|j| j.source != "local").unwrap_or(false);
            if !visible {
                media_error(StatusCode::NOT_FOUND, "not_found", "job not found", &request_id)
            } else {
                match media.cancel(&id) {
                    Ok(true) => media_json(StatusCode::OK, json!({"id": id, "canceled": true}), &request_id),
                    Ok(false) => media_error(StatusCode::CONFLICT, "not_cancelable", "job cannot be canceled now", &request_id),
                    Err(_) => media_error(StatusCode::INTERNAL_SERVER_ERROR, "internal", "cancel failed", &request_id),
                }
            }
        }
        UpstreamRoute::MediaJobContent => {
            let id = path_only
                .trim_start_matches("/v1/media/jobs/")
                .trim_end_matches("/content")
                .to_string();
            let job = media.store.get_job(&id).ok().flatten();
            let Some(job) = job.filter(|j| j.source != "local" && j.status == "succeeded") else {
                let resp = media_error(StatusCode::NOT_FOUND, "not_found", "job output not available", &request_id);
                record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 404, "error", bytes_in, Some("not_found"));
                return resp;
            };
            let Some(path) = job.output_path.clone() else {
                let resp = media_error(StatusCode::NOT_FOUND, "not_found", "job output not available", &request_id);
                record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 404, "error", bytes_in, Some("not_found"));
                return resp;
            };
            let Ok(data) = std::fs::read(&path) else {
                let resp = media_error(StatusCode::NOT_FOUND, "not_found", "job output file missing", &request_id);
                record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 404, "error", bytes_in, Some("not_found"));
                return resp;
            };
            let ext = std::path::Path::new(&path).extension().and_then(|e| e.to_str()).unwrap_or("bin").to_ascii_lowercase();
            let mime = match ext.as_str() {
                "mp4" => "video/mp4",
                "webm" => "video/webm",
                "mov" => "video/quicktime",
                "jpg" | "jpeg" => "image/jpeg",
                _ => "image/png",
            };
            let mut resp = ([(header::CONTENT_TYPE, mime)], Body::from(data.clone())).into_response();
            if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{}.{}\"", job.id, ext)) {
                resp.headers_mut().insert(header::CONTENT_DISPOSITION, v);
            }
            if let Ok(v) = HeaderValue::from_str(&request_id) {
                resp.headers_mut().insert("x-finestar-request-id", v);
            }
            record_simple(&state, &request_id, started_wall_ms, started, &endpoint_path, 200, "ok", bytes_in, None);
            return resp;
        }
        _ => media_error(StatusCode::NOT_FOUND, "not_found", "route is not allowed", &request_id),
    };
    let status = resp.status().as_u16() as i64;
    let ok = resp.status().is_success();
    record_simple(
        &state,
        &request_id,
        started_wall_ms,
        started,
        &endpoint_path,
        status,
        if ok { "ok" } else { "error" },
        bytes_in,
        if ok { None } else { Some("media_error") },
    );
    resp
}
