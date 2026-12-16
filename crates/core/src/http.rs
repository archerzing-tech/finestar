use axum::body::Body;
use axum::extract::{Query, Request, State};
use axum::http::{header, Method, StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use crate::config::AppConfig;
use crate::runtime::AppRuntime;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
struct Ctx {
    rt: Arc<AppRuntime>,
    ui_dir: Option<PathBuf>,
}

pub fn default_http_port() -> u16 {
    std::env::var("FINESTAR_HTTP_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .unwrap_or(18499)
}

pub fn resolve_ui_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("FINESTAR_UI_DIR") {
        let p = PathBuf::from(dir);
        if p.join("index.html").exists() {
            return Some(p);
        }
    }
    let exe = std::env::current_exe().ok()?;
    let exe_dir = exe.parent()?;
    let candidates = [
        exe_dir.join("ui"),
        exe_dir.join("../Resources/ui"),
        exe_dir.join("../../../apps/desktop/dist"),
        exe_dir.join("../../apps/desktop/dist"),
        PathBuf::from("apps/desktop/dist"),
    ];
    candidates.into_iter().find(|p| p.join("index.html").exists())
}

pub fn spawn(rt: Arc<AppRuntime>, port: u16, ui_dir: Option<PathBuf>) {
    tokio::spawn(async move {
        serve(rt, port, ui_dir).await;
    });
}

pub async fn serve(rt: Arc<AppRuntime>, port: u16, ui_dir: Option<PathBuf>) {
    let ctx = Ctx { rt, ui_dir };
    let app = Router::new()
        .route("/api/snapshot", get(snapshot))
        .route("/api/service/start", post(start))
        .route("/api/service/stop", post(stop))
        .route("/api/remote", post(remote))
        .route("/api/apikey", post(apikey))
        .route("/api/autostart", get(get_autostart).post(set_autostart))
        .route("/api/config", get(get_config).put(set_config))
        .route("/api/stats", get(stats))
        .route("/api/logs", get(logs))
        .route("/api/requests", get(requests))
        .route("/api/tailscale", get(tailscale))
        .route("/api/tailscale/install", post(install_tailscale))
        .route("/api/strata/install", post(install_strata))
        .route("/api/strata", get(strata))
        .route("/api/updates", get(updates))
        .route("/api/connect", get(connect))
        .fallback(static_file)
        .layer(axum::middleware::from_fn(cors))
        .with_state(ctx);
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => {
            if let Err(e) = axum::serve(listener, app).await {
                eprintln!("control http server error: {e}");
            }
        }
        Err(e) => {
            eprintln!("control http bind 127.0.0.1:{port} failed: {e}");
        }
    }
}

async fn cors(req: Request, next: Next) -> Response {
    let mut resp = if req.method() == Method::OPTIONS {
        StatusCode::NO_CONTENT.into_response()
    } else {
        next.run(req).await
    };
    let h = resp.headers_mut();
    h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, "*".parse().unwrap());
    h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, "GET,POST,PUT,OPTIONS".parse().unwrap());
    h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, "content-type,authorization".parse().unwrap());
    resp
}

fn snapshot_value(rt: &AppRuntime) -> Value {
    serde_json::to_value(rt.snapshot()).unwrap_or_else(|_| json!({}))
}

async fn snapshot(State(ctx): State<Ctx>) -> Json<Value> {
    Json(snapshot_value(&ctx.rt))
}

async fn start(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.start_service().await {
        Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
        Err(e) => Json(json!({ "ok": false, "error": e, "data": snapshot_value(&ctx.rt) })),
    }
}

async fn stop(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.stop_service().await {
        Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
        Err(e) => Json(json!({ "ok": false, "error": e, "data": snapshot_value(&ctx.rt) })),
    }
}

async fn remote(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let enabled = body.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    match ctx.rt.set_remote_enabled(enabled).await {
        Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
        Err(e) => Json(json!({ "ok": false, "error": e, "data": snapshot_value(&ctx.rt) })),
    }
}

async fn apikey(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let action = body.get("action").and_then(Value::as_str).unwrap_or("status");
    match action {
        "enable" => match ctx.rt.set_api_key(true) {
            Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
            Err(e) => Json(json!({ "ok": false, "error": e })),
        },
        "disable" => match ctx.rt.set_api_key(false) {
            Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
            Err(e) => Json(json!({ "ok": false, "error": e })),
        },
        "rotate" => match ctx.rt.rotate_api_key() {
            Ok(key) => Json(json!({ "ok": true, "data": { "key": key } })),
            Err(e) => Json(json!({ "ok": false, "error": e })),
        },
        "show" => Json(json!({ "ok": true, "data": { "key": ctx.rt.raw_api_key() } })),
        _ => Json(json!({ "ok": true, "data": { "required": ctx.rt.config().api_key_required, "preview": snapshot_value(&ctx.rt)["api_key_preview"] } })),
    }
}

async fn get_autostart(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "enabled": ctx.rt.config().autostart_app, "active": ctx.rt.autostart_enabled() }))
}

async fn set_autostart(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let enabled = body.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    match ctx.rt.set_autostart(enabled) {
        Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn get_config(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!(ctx.rt.config()))
}

async fn set_config(State(ctx): State<Ctx>, Json(cfg): Json<AppConfig>) -> Json<Value> {
    match ctx.rt.update_config(cfg) {
        Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn stats(State(ctx): State<Ctx>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let range = q.get("range").map(String::as_str).unwrap_or("today");
    match ctx.rt.stats(range) {
        Ok(s) => Json(json!({ "ok": true, "data": s })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn logs(State(ctx): State<Ctx>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(100);
    Json(json!({ "ok": true, "data": ctx.rt.recent_logs(limit) }))
}

async fn requests(State(ctx): State<Ctx>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(100);
    Json(json!({ "ok": true, "data": ctx.rt.recent_requests(limit) }))
}

async fn tailscale(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.tailscale_status().await }))
}

async fn install_tailscale(State(ctx): State<Ctx>) -> Json<Value> {
    match crate::install::install_tailscale().await {
        Ok(message) => {
            let status = ctx.rt.tailscale_status().await;
            Json(json!({ "ok": true, "data": status, "message": message }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn install_strata(State(ctx): State<Ctx>) -> Json<Value> {
    match crate::install::install_strata().await {
        Ok(_) => {
            let probe = ctx.rt.strata_probe().await;
            let cfg = ctx.rt.config();
            let (started, message) = if !probe.available {
                (
                    false,
                    format!(
                        "Strata 已安装，但尚未检测到可执行文件{}",
                        probe.detail.as_deref().map(|d| format!("：{d}")).unwrap_or_default()
                    ),
                )
            } else if !cfg.model_path.trim().is_empty() {
                match ctx.rt.start_service().await {
                    Ok(_) => (true, "Strata 已安装并启动服务".to_string()),
                    Err(e) => (false, format!("Strata 已安装，但启动服务失败：{e}")),
                }
            } else {
                (false, "Strata 已安装；请选择模型后启动服务".to_string())
            };
            Json(json!({ "ok": true, "data": probe, "started": started, "message": message }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn strata(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.strata_probe().await }))
}

async fn updates(State(ctx): State<Ctx>) -> Json<Value> {
    let (strata, ts, latest_tailscale) = tokio::join!(
        ctx.rt.strata_probe(),
        ctx.rt.tailscale_status(),
        crate::install::latest_tailscale_version(),
    );
    let latest_strata = if strata.available { crate::install::latest_strata_version().await } else { None };
    let strata_current = if strata.available { strata.version.clone() } else { None };
    let ts_current = if ts.installed { ts.version } else { None };
    let info = crate::install::UpdatesInfo {
        strata: crate::install::component_update(strata_current, latest_strata),
        tailscale: crate::install::component_update(ts_current, latest_tailscale),
    };
    Json(json!({ "ok": true, "data": info }))
}

async fn connect(State(ctx): State<Ctx>) -> Json<Value> {
    let snap = ctx.rt.snapshot();
    let raw_key = ctx.rt.raw_api_key();
    let root = snap.local_base_url.trim_end_matches("/v1").to_string();
    let key_display = if snap.api_key_required {
        raw_key.unwrap_or_else(|| "<your-api-key>".into())
    } else {
        "not-needed".into()
    };
    let remote_root = snap.remote_base_url.as_ref().map(|u| u.trim_end_matches("/v1").to_string());
    Json(json!({
        "ok": true,
        "data": {
            "base_url": snap.local_base_url,
            "root_url": root,
            "remote_base_url": snap.remote_base_url,
            "remote_root_url": remote_root,
            "api_key_required": snap.api_key_required,
            "model": snap.model_name,
            "env": format!(
                "export OPENAI_BASE_URL={} OPENAI_API_KEY={}\nexport ANTHROPIC_BASE_URL={} ANTHROPIC_AUTH_TOKEN={}",
                snap.local_base_url, key_display, root,
                if snap.api_key_required { key_display.clone() } else { "not-needed".into() }
            ),
            "curl": format!(
                "curl {}/chat/completions \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer {}' \\\n  -d '{{\"model\":\"{}\",\"stream\":true,\"messages\":[{{\"role\":\"user\",\"content\":\"hi\"}}]}}'",
                snap.local_base_url,
                if snap.api_key_required { key_display } else { "not-needed".into() },
                snap.model_name
            )
        }
    }))
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        _ => "application/octet-stream",
    }
}

async fn static_file(State(ctx): State<Ctx>, method: Method, uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/').to_string();
    if path.starts_with("api/") || path == "api" {
        return (StatusCode::NOT_FOUND, Json(json!({ "ok": false, "error": "not found" }))).into_response();
    }
    if method != Method::GET && method != Method::HEAD {
        return StatusCode::METHOD_NOT_ALLOWED.into_response();
    }
    let Some(dir) = &ctx.ui_dir else {
        return (StatusCode::OK, [(header::CONTENT_TYPE, "text/plain; charset=utf-8")], "FineStar control API").into_response();
    };
    let rel = path.trim_start_matches('/');
    let candidate = if rel.is_empty() { dir.join("index.html") } else { dir.join(rel) };
    let safe = candidate.starts_with(dir) && candidate.is_file();
    let target = if safe { candidate } else { dir.join("index.html") };
    match tokio::fs::read(&target).await {
        Ok(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, content_type(&target)), (header::CACHE_CONTROL, "no-cache")],
            Body::from(bytes),
        )
            .into_response(),
        Err(_) => (StatusCode::NOT_FOUND, "not found").into_response(),
    }
}
