use axum::body::Body;
use axum::extract::{Path as AxPath, Query, Request, State};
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
        .route("/api/lan/firewall/fix", post(fix_lan_firewall))
        .route("/api/remote", post(remote))
        .route("/api/public", post(public_access))
        .route("/api/remote-hosts", get(remote_hosts))
        .route("/api/remote-hosts/save", post(remote_host_save))
        .route("/api/remote-hosts/delete", post(remote_host_delete))
        .route("/api/remote-hosts/active", post(remote_host_active))
        .route("/api/remote-hosts/test", post(remote_host_test))
        .route("/api/apikey", post(apikey))
        .route("/api/autostart", get(get_autostart).post(set_autostart))
        .route("/api/config", get(get_config).put(set_config))
        .route("/api/stats", get(stats))
        .route("/api/logs", get(logs))
        .route("/api/logs/clear", post(clear_logs))
        .route("/api/requests", get(requests))
        .route("/api/tailscale", get(tailscale))
        .route("/api/tailscale/start", post(start_tailscale))
        .route("/api/tailscale/open-login", post(open_tailscale_login))
        .route("/api/tailscale/install", post(install_tailscale))
        .route("/api/diagnose", post(diagnose))
        .route("/api/remote/firewall", get(remote_firewall))
        .route("/api/remote/firewall/fix", post(fix_remote_firewall))
        .route("/api/strata/install", post(install_strata))
        .route("/api/engines", get(engines))
        .route("/api/engines/install", post(install_engine))
        .route("/api/install/progress", get(install_progress))
        .route("/api/install/pause", post(install_pause))
        .route("/api/install/resume", post(install_resume))
        .route("/api/strata", get(strata))
        .route("/api/runtime", get(runtime_info))
        .route("/api/runtime/rollback", post(runtime_rollback))
        .route("/api/storage", get(storage))
        .route("/api/storage/clean", post(storage_clean))
        .route("/api/storage/open", post(storage_open))
        .route("/api/models", get(models))
        .route("/api/models/select", post(select_model))
        .route("/api/models/catalog", get(models_catalog))
        .route("/api/models/download", post(model_download))
        .route("/api/models/download/pause", post(model_download_pause))
        .route("/api/models/download/resume", post(model_download))
        .route("/api/models/download/cancel", post(model_download_cancel))
        .route("/api/downloads", get(downloads_list))
        .route("/api/dialog/folder", post(dialog_folder))
        .route("/api/dialog/file", post(dialog_file))
        .route("/api/accel", get(accel))
        .route("/api/proxy/test", post(proxy_test))
        .route("/api/updates", get(updates))
        .route("/api/app/update", get(app_update))
        .route("/api/app/update/apply", post(app_update_apply))
        .route("/api/app/update/progress", get(app_update_progress))
        .route("/api/connect", get(connect))
        .route("/api/media/snapshot", get(media_snapshot))
        .route("/api/media/catalog", get(media_catalog))
        .route("/api/media/models/download", post(media_models_download))
        .route("/api/media/setup/engine", post(media_setup_engine))
        .route("/api/media/setup", get(media_setup))
        .route("/api/media/setup/apply", post(media_setup_apply))
        .route("/api/media/models/delete", post(media_models_delete))
        .route("/api/media/probe", post(media_probe))
        .route("/api/media/doctor", post(media_doctor))
        .route("/api/media/preflight", post(media_preflight))
        .route("/api/media/jobs", get(media_jobs).post(media_job_create))
        .route("/api/media/jobs/{id}/cancel", post(media_job_cancel))
        .route("/api/media/jobs/{id}/retry", post(media_job_retry))
        .route("/api/media/jobs/{id}/log", get(media_job_log))
        .route("/api/media/queue/pause", post(media_queue_pause))
        .route("/api/media/queue/resume", post(media_queue_resume))
        .route("/api/media/gpu/yield", post(media_gpu_yield))
        .route("/api/media/outputs", get(media_outputs))
        .route("/api/media/outputs/{id}/star", post(media_output_star))
        .route("/api/media/outputs/{id}/delete", post(media_output_delete))
        .route("/api/media/outputs/{id}/file", get(media_output_file))
        .route("/api/media/outputs/{id}/export", post(media_output_export))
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
    if let Some(holder) = ctx.rt.llm_gpu_conflict() {
        return Json(json!({
            "ok": false,
            "code": "gpu_busy",
            "error": format!("显卡 GPU {} 正被{}占用", holder.device, holder.label),
            "data": {
                "holder": holder,
                "reason": if ctx.rt.media().has_running_job() { "use" } else { "idle" },
                "snapshot": snapshot_value(&ctx.rt)
            }
        }));
    }
    let rt = ctx.rt.clone();
    tokio::spawn(async move {
        let _ = rt.start_service().await;
    });
    Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) }))
}

async fn stop(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.stop_service().await {
        Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
        Err(e) => Json(json!({ "ok": false, "error": e, "data": snapshot_value(&ctx.rt) })),
    }
}

async fn remote_firewall(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.remote_firewall().await }))
}

async fn fix_remote_firewall(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.fix_remote_firewall().await {
        Ok(()) => Json(json!({ "ok": true, "data": ctx.rt.remote_firewall().await })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn fix_lan_firewall(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.fix_lan_firewall().await {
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

async fn public_access(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let enabled = body.get("enabled").and_then(Value::as_bool).unwrap_or(false);
    let enable_key = body.get("enable_api_key").and_then(Value::as_bool).unwrap_or(false);
    match ctx.rt.set_public_enabled(enabled, enable_key).await {
        Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
        Err(e) => Json(json!({ "ok": false, "error": e, "data": snapshot_value(&ctx.rt) })),
    }
}

async fn clear_logs(State(ctx): State<Ctx>) -> Json<Value> {
    ctx.rt.clear_logs();
    Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) }))
}

async fn remote_hosts(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.list_remote_hosts() }))
}

async fn remote_host_save(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let id = body.get("id").and_then(Value::as_str);
    let name = body.get("name").and_then(Value::as_str).unwrap_or("");
    let root_url = body.get("root_url").and_then(Value::as_str).unwrap_or("");
    let api_key = body.get("api_key").and_then(Value::as_str);
    let clear_key = body.get("clear_key").and_then(Value::as_bool).unwrap_or(false);
    let active = body.get("active").and_then(Value::as_bool).unwrap_or(false);
    match ctx.rt.save_remote_host(id, name, root_url, api_key, clear_key) {
        Ok(mut hosts) => {
            if active {
                let root = root_url.trim().trim_end_matches('/');
                if let Some(host) = hosts.iter().find(|h| h.root_url == root) {
                    let host_id = host.id.clone();
                    if let Ok(next) = ctx.rt.set_active_remote(&host_id) {
                        hosts = next;
                    }
                }
            }
            Json(json!({ "ok": true, "data": hosts }))
        }
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn remote_host_delete(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    match ctx.rt.delete_remote_host(id) {
        Ok(hosts) => Json(json!({ "ok": true, "data": hosts })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn remote_host_active(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    match ctx.rt.set_active_remote(id) {
        Ok(hosts) => Json(json!({ "ok": true, "data": hosts })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn remote_host_test(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("");
    match ctx.rt.test_remote_host(id).await {
        Ok(result) => Json(json!({ "ok": true, "data": result })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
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

async fn open_tailscale_login(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.open_tailscale_login().await {
        Ok(opened) => Json(json!({ "ok": true, "data": { "opened": opened } })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn start_tailscale(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.start_tailscale().await {
        Ok(st) => Json(json!({ "ok": true, "data": st })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn diagnose(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.diagnose().await {
        Ok(advice) => Json(json!({ "ok": true, "data": { "advice": advice } })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn install_tailscale(State(ctx): State<Ctx>) -> Json<Value> {
    let started = crate::install::claim_install(
        crate::install::COMPONENT_TAILSCALE,
        "获取 Tailscale 最新版本",
    );
    if started {
        let cfg = ctx.rt.config();
        let mirror = cfg.tailscale_mirror.clone();
        let local = cfg.tailscale_installer.clone();
        // Run detached from the HTTP request so switching pages or dropping the request cannot cancel it.
        tokio::spawn(async move {
            let _ = crate::install::install_tailscale(&mirror, &local).await;
        });
    }
    Json(json!({ "ok": true, "started": started, "running": true }))
}

async fn install_progress() -> Json<Value> {
    Json(json!({
        "ok": true,
        "data": {
            "tailscale": crate::install::progress(crate::install::COMPONENT_TAILSCALE),
            "strata": crate::install::progress(crate::install::COMPONENT_STRATA),
            "llamacpp": crate::install::progress(crate::install::COMPONENT_LLAMA),
        }
    }))
}

fn install_component(body: &Value) -> Option<&'static str> {
    match body.get("component").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "tailscale" => Some(crate::install::COMPONENT_TAILSCALE),
        "strata" => Some(crate::install::COMPONENT_STRATA),
        "llamacpp" | "llama.cpp" | "llama" => Some(crate::install::COMPONENT_LLAMA),
        _ => None,
    }
}

async fn install_pause(Json(body): Json<Value>) -> Json<Value> {
    let Some(component) = install_component(&body) else {
        return Json(json!({ "ok": false, "error": "未知的下载组件" }));
    };
    match crate::install::pause_install(component) {
        Some(p) => Json(json!({ "ok": true, "data": p })),
        None => Json(json!({ "ok": false, "error": "当前状态无法暂停" })),
    }
}

async fn install_resume(Json(body): Json<Value>) -> Json<Value> {
    let Some(component) = install_component(&body) else {
        return Json(json!({ "ok": false, "error": "未知的下载组件" }));
    };
    match crate::install::resume_install(component) {
        Some(p) => Json(json!({ "ok": true, "data": p })),
        None => Json(json!({ "ok": false, "error": "当前状态无法继续" })),
    }
}

async fn models(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.list_models() }))
}

async fn select_model(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let id = body.get("id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return Json(json!({ "ok": false, "error": "缺少模型 id" }));
    }
    match ctx.rt.select_model(id) {
        Ok(_) => Json(json!({ "ok": true, "data": snapshot_value(&ctx.rt) })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

fn body_id(body: &Value) -> &str {
    body.get("id").and_then(Value::as_str).unwrap_or("").trim()
}

async fn models_catalog(State(ctx): State<Ctx>) -> Json<Value> {
    let dir = ctx.rt.effective_models_dir();
    let items = crate::catalog::items(dir.as_deref(), ctx.rt.downloads());
    let strata_dir = crate::models::strata_data_dir();
    let strata_items = crate::strata_catalog::items(dir.as_deref(), ctx.rt.downloads(), strata_dir.as_deref());
    Json(json!({
        "ok": true,
        "data": {
            "models_dir": dir.map(|p| crate::models::path_display(&p)),
            "models": items,
            "strata_models": strata_items,
        }
    }))
}

async fn model_download(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let id = body_id(&body);
    if id.is_empty() {
        return Json(json!({ "ok": false, "error": "缺少模型 id" }));
    }
    let Some(dir) = ctx.rt.effective_models_dir() else {
        return Json(json!({ "ok": false, "error": "请先设置模型存储位置" }));
    };
    let cfg = ctx.rt.config();
    if let Some(model) = crate::strata_catalog::find(id) {
        let strata_bin = crate::providers::strata::resolve_bin_in(
            &cfg.strata_bin,
            cfg.engines_root().as_deref(),
        );
        return match ctx
            .rt
            .downloads()
            .start_strata(&model, &dir, &cfg.hf_endpoint, &strata_bin)
        {
            Ok(job) => Json(json!({ "ok": true, "data": job })),
            Err(e) => Json(json!({ "ok": false, "error": e })),
        };
    }
    let Some(model) = crate::catalog::find(id) else {
        return Json(json!({ "ok": false, "error": format!("目录中不存在模型：{id}") }));
    };
    match ctx.rt.downloads().start(&model, &dir, &cfg.hf_endpoint) {
        Ok(job) => Json(json!({ "ok": true, "data": job })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn model_download_pause(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let id = body_id(&body);
    if id.is_empty() {
        return Json(json!({ "ok": false, "error": "缺少模型 id" }));
    }
    match ctx.rt.downloads().pause(id) {
        Ok(job) => Json(json!({ "ok": true, "data": job })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn model_download_cancel(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let id = body_id(&body);
    if id.is_empty() {
        return Json(json!({ "ok": false, "error": "缺少模型 id" }));
    }
    match ctx.rt.downloads().cancel(id) {
        Ok(job) => Json(json!({ "ok": true, "data": job })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn downloads_list(State(ctx): State<Ctx>) -> Json<Value> {
    let jobs = ctx.rt.downloads().jobs();
    let active = jobs.iter().any(|j| j.state.is_active());
    Json(json!({ "ok": true, "data": { "jobs": jobs, "active": active } }))
}

async fn dialog_folder(State(_ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let initial = body.get("initial").and_then(Value::as_str);
    let title = body.get("title").and_then(Value::as_str).unwrap_or("选择模型存储目录");
    match crate::dialog::pick_folder(initial, title).await {
        Ok(path) => Json(json!({ "ok": true, "data": { "path": path } })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn dialog_file(State(_ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let initial = body.get("initial").and_then(Value::as_str);
    match crate::dialog::pick_file(initial).await {
        Ok(path) => Json(json!({ "ok": true, "data": { "path": path } })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn accel(State(ctx): State<Ctx>) -> Json<Value> {
    let cfg = ctx.rt.config();
    let mut data = serde_json::to_value(crate::accel::presets()).unwrap_or_else(|_| json!({}));
    if let Some(obj) = data.as_object_mut() {
        obj.insert("github_mirror".into(), json!(cfg.github_mirror));
        obj.insert("hf_endpoint".into(), json!(cfg.hf_endpoint));
        obj.insert(
            "active_github_mirrors".into(),
            json!(crate::accel::github_mirror_prefixes(&cfg.github_mirror)),
        );
    }
    Json(json!({ "ok": true, "data": data }))
}

fn proxy_test_error(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "连接超时".into()
    } else if e.is_connect() {
        "无法连接".into()
    } else {
        let text = e.to_string();
        if text.len() > 160 {
            format!("{}…", &text[..160])
        } else {
            text
        }
    }
}

async fn proxy_probe_target(client: &reqwest::Client, url: &str) -> (bool, Option<u16>, u64, Option<String>) {
    let started = std::time::Instant::now();
    match client.get(url).send().await {
        Ok(resp) => {
            let code = resp.status().as_u16();
            let ok = (200..400).contains(&code);
            (ok, Some(code), started.elapsed().as_millis() as u64, if ok { None } else { Some(format!("HTTP {code}")) })
        }
        Err(e) => (false, e.status().map(|s| s.as_u16()), started.elapsed().as_millis() as u64, Some(proxy_test_error(&e))),
    }
}

/// Test the proxy option that is currently typed in Settings, even before it is saved.
async fn proxy_test(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let fallback = ctx.rt.config().download_proxy;
    let raw = body.get("proxy").and_then(Value::as_str).unwrap_or(fallback.as_str()).trim().to_string();
    let mode = if raw.is_empty() { "system".to_string() } else { raw };
    let lower = mode.to_ascii_lowercase();
    let is_system = lower == "system";
    let is_direct = lower == "direct";
    let builder = reqwest::Client::builder()
        .user_agent(format!("FineStar/{} proxy-test", env!("CARGO_PKG_VERSION")))
        .connect_timeout(std::time::Duration::from_secs(6))
        .timeout(std::time::Duration::from_secs(10));
    let builder = if is_system {
        builder
    } else if is_direct {
        builder.no_proxy()
    } else {
        if !(lower.starts_with("http://") || lower.starts_with("https://")) {
            return Json(json!({ "ok": false, "error": "代理地址格式不正确，应以 http:// 或 https:// 开头" }));
        }
        match reqwest::Proxy::all(&mode) {
            Ok(proxy) => builder.proxy(proxy),
            Err(e) => return Json(json!({ "ok": false, "error": format!("代理地址无效：{e}") })),
        }
    };
    let client = match builder.build() {
        Ok(c) => c,
        Err(e) => return Json(json!({ "ok": false, "error": format!("无法创建测试请求：{e}") })),
    };
    let targets = [
        ("github", "GitHub", "https://github.com/"),
        ("hf", "Hugging Face mirror", "https://hf-mirror.com/"),
        ("google", "Google", "https://www.google.com/generate_204"),
    ];
    let ((a, b, c)) = tokio::join!(
        proxy_probe_target(&client, targets[0].2),
        proxy_probe_target(&client, targets[1].2),
        proxy_probe_target(&client, targets[2].2),
    );
    let probes = [a, b, c];
    let mut rows = Vec::with_capacity(targets.len());
    let mut passed = 0usize;
    for (i, (id, label, _url)) in targets.iter().enumerate() {
        let (ok, status, ms, error) = &probes[i];
        if *ok {
            passed += 1;
        }
        rows.push(json!({
            "id": id,
            "label": label,
            "ok": ok,
            "status": status,
            "ms": ms,
            "error": error,
        }));
    }
    Json(json!({
        "ok": true,
        "data": {
            "proxy": mode,
            "ok": passed == targets.len(),
            "passed": passed,
            "total": targets.len(),
            "targets": rows,
        }
    }))
}

async fn install_strata(State(ctx): State<Ctx>) -> Json<Value> {
    let github_mirror = ctx.rt.config().github_mirror;
    let engines_dir = ctx.rt.config().engines_root();
    let started = crate::install::claim_install(
        crate::install::COMPONENT_STRATA,
        "获取 Strata 安装脚本",
    );
    if started {
        let rt = ctx.rt.clone();
        // Run detached from the HTTP request so page switches never cancel the download/install.
        tokio::spawn(async move {
            let was_running = rt.snapshot().state == "available";
            let _ = rt.backup_strata_for_update();
            let _ = rt.stop_service().await;
            let result = crate::install::install_strata(&github_mirror, engines_dir.as_deref()).await;
            if result.is_ok() {
                // With a custom engines folder, point the config at the newly installed
                // binary (an old absolute path from a previous install would otherwise win).
                if engines_dir.is_some() {
                    let mut cfg = rt.config();
                    let resolved = crate::providers::strata::resolve_bin_in(
                        "strata",
                        engines_dir.as_deref(),
                    );
                    if resolved != cfg.strata_bin {
                        cfg.strata_bin = resolved;
                        let _ = rt.update_config(cfg);
                    }
                }
                let probe = rt.strata_probe().await;
                let cfg = rt.config();
                let message = if !probe.available {
                    format!(
                        "Strata 已安装，但尚未检测到可执行文件{}",
                        probe.detail.as_deref().map(|d| format!("：{d}")).unwrap_or_default()
                    )
                } else if was_running || !cfg.model_path.trim().is_empty() {
                    match rt.start_service().await {
                        Ok(_) => "Strata 已安装并启动服务".to_string(),
                        Err(e) => format!("Strata 已安装，但启动服务失败：{e}"),
                    }
                } else {
                    "Strata 已安装；请选择模型后启动服务".to_string()
                };
                crate::install::set_done_message(crate::install::COMPONENT_STRATA, &message);
            } else if was_running {
                let _ = rt.start_service().await;
            }
        });
    }
    Json(json!({ "ok": true, "started": started, "running": true }))
}

async fn engines(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.engine_probes().await }))
}

async fn install_engine(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let engine = body.get("engine").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase();
    match engine.as_str() {
        "llama.cpp" | "llamacpp" | "llama" => {
            let config = ctx.rt.config();
            let engines_dir = config.engines_root();
            let github_mirror = config.github_mirror;
            let started = crate::install::claim_install(
                crate::install::COMPONENT_LLAMA,
                "获取 llama.cpp 最新版本",
            );
            if started {
                let rt = ctx.rt.clone();
                tokio::spawn(async move {
                    let data_dir = rt.paths().data_dir.clone();
                    let result = crate::install::install_llamacpp(
                        &github_mirror,
                        &data_dir,
                        engines_dir.as_deref(),
                    )
                    .await;
                    if result.is_ok() {
                        let mut cfg = rt.config();
                        let resolved = crate::engines::resolve_llama_bin(
                            "llama-server",
                            Some(&data_dir),
                            engines_dir.as_deref(),
                        );
                        cfg.llama_bin = resolved;
                        let _ = rt.update_config(cfg);
                        crate::install::set_done_message(
                            crate::install::COMPONENT_LLAMA,
                            "llama.cpp 已安装，可运行 GGUF 模型",
                        );
                    }
                });
            }
            Json(json!({ "ok": true, "started": started, "running": true }))
        }
        "maya" => Json(json!({
            "ok": false,
            "error": "Project Maya 需要先按官方文档安装（git clone https://github.com/mw00/project-maya && ./setup.sh），安装后 FineStar 会自动检测其模型配置"
        })),
        other => Json(json!({ "ok": false, "error": format!("不支持自动安装的引擎：{other}") })),
    }
}

async fn strata(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.strata_probe().await }))
}

async fn runtime_info(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.runtime_info().await }))
}

async fn runtime_rollback(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.rollback_strata().await {
        Ok(_) => Json(json!({
            "ok": true,
            "data": snapshot_value(&ctx.rt),
            "runtime": ctx.rt.runtime_info().await
        })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn storage(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.storage_info() }))
}

async fn storage_clean(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.clean_storage() {
        Ok(res) => Json(json!({ "ok": true, "data": res })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn storage_open(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let target = body.get("target").and_then(Value::as_str).unwrap_or("models");
    match ctx.rt.open_storage_path(target) {
        Ok(_) => Json(json!({ "ok": true })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn updates(State(ctx): State<Ctx>) -> Json<Value> {
    let (strata, ts, latest_tailscale) = tokio::join!(
        ctx.rt.strata_probe(),
        ctx.rt.tailscale_status(),
        crate::install::latest_tailscale_version(),
    );
    let latest_strata = if strata.available {
        crate::install::latest_strata_version(&ctx.rt.config().github_mirror).await
    } else {
        None
    };
    let strata_current = if strata.available { strata.version.clone() } else { None };
    let ts_current = if ts.installed { ts.version } else { None };
    let info = crate::install::UpdatesInfo {
        strata: crate::install::component_update(strata_current, latest_strata),
        tailscale: crate::install::component_update(ts_current, latest_tailscale),
    };
    Json(json!({ "ok": true, "data": info }))
}

async fn app_update(State(ctx): State<Ctx>) -> Json<Value> {
    let mirror = ctx.rt.config().github_mirror;
    let info = crate::updater::check(&mirror).await;
    Json(json!({ "ok": true, "data": info }))
}

async fn app_update_progress() -> Json<Value> {
    Json(json!({ "ok": true, "data": crate::updater::progress() }))
}

async fn app_update_apply(State(ctx): State<Ctx>) -> Json<Value> {
    let mirror = ctx.rt.config().github_mirror;
    let info = crate::updater::check(&mirror).await;
    if !info.available {
        return Json(json!({ "ok": false, "error": info.error.unwrap_or_else(|| "已是最新版本".into()) }));
    }
    match crate::updater::start_apply(info, ctx.rt.data_dir(), mirror) {
        Ok(()) => Json(json!({ "ok": true, "started": true })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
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
    let lan_root = snap.lan_base_url.as_ref().map(|u| u.trim_end_matches("/v1").to_string());
    let lan_root_v6 = snap.lan_base_url_v6.as_ref().map(|u| u.trim_end_matches("/v1").to_string());
    Json(json!({
        "ok": true,
        "data": {
            "base_url": snap.local_base_url,
            "root_url": root,
            "lan_base_url": snap.lan_base_url,
            "lan_root_url": lan_root,
            "lan_base_url_v6": snap.lan_base_url_v6,
            "lan_root_url_v6": lan_root_v6,
            "remote_base_url": snap.remote_base_url,
            "remote_root_url": remote_root,
            "remote_mode": snap.remote.mode,
            "remote_state": snap.remote.state,
            "remote_detail": snap.remote.detail,
            "remote_fallback_reason": snap.remote.fallback_reason,
            "lan_firewall": snap.lan_firewall,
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

fn valid_short_id(id: &str) -> bool {
    id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit())
}

async fn media_snapshot(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.media().snapshot() }))
}

async fn media_catalog(State(ctx): State<Ctx>) -> Json<Value> {
    Json(json!({ "ok": true, "data": ctx.rt.media().catalog_view() }))
}

async fn media_models_download(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let ids: Vec<String> = body
        .get("model_ids")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let result = if let Some(bundle) = body.get("bundle_id").and_then(Value::as_str) {
        ctx.rt.media().start_bundle_download(bundle)
    } else if !ids.is_empty() {
        ctx.rt.media().start_model_downloads(ids)
    } else {
        Err("缺少 bundle_id 或 model_ids".into())
    };
    match result {
        Ok(queued) => Json(json!({ "ok": true, "data": { "queued": queued } })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_setup_engine(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.media().start_engine_install() {
        Ok(()) => Json(json!({ "ok": true, "data": ctx.rt.media().engine_setup() })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_setup(State(ctx): State<Ctx>) -> Json<Value> {
    let media = ctx.rt.media();
    let steps = media.setup_steps();
    let snap = media.snapshot();
    Json(json!({
        "ok": true,
        "data": {
            "steps": steps,
            "ready": snap.readiness.ready,
            "setup_done": snap.settings.setup_done,
            "engine_setup": snap.engine_setup,
            "ffmpeg_setup": snap.ffmpeg_setup,
        }
    }))
}

async fn media_setup_apply(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let step = body.get("step").and_then(Value::as_str).unwrap_or("");
    if step == "all" {
        return match ctx.rt.media().start_all_install() {
            Ok(started) => Json(json!({ "ok": true, "data": { "started": started } })),
            Err(e) => Json(json!({ "ok": false, "error": e })),
        };
    }
    let result = match step {
        "engine" => ctx.rt.media().start_engine_install(),
        "ffmpeg" => ctx.rt.media().start_ffmpeg_install(),
        other => Err(format!("不支持的步骤：{other}")),
    };
    match result {
        Ok(()) => Json(json!({ "ok": true, "data": ctx.rt.media().snapshot() })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_models_delete(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let id = body.get("model_id").and_then(Value::as_str).unwrap_or("").trim();
    if id.is_empty() {
        return Json(json!({ "ok": false, "error": "缺少 model_id" }));
    }
    match ctx.rt.media().delete_model(id) {
        Ok(()) => Json(json!({ "ok": true, "data": ctx.rt.media().snapshot() })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_probe(State(ctx): State<Ctx>) -> Json<Value> {
    let probe = ctx.rt.media().probe_engine().await;
    Json(json!({ "ok": true, "data": probe }))
}

async fn media_doctor(State(ctx): State<Ctx>) -> Json<Value> {
    let doc = ctx.rt.media().doctor().await;
    Json(json!({ "ok": true, "data": doc }))
}

async fn media_preflight(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let Some(recipe_value) = body.get("recipe") else {
        return Json(json!({ "ok": false, "code": "invalid", "error": "缺少 recipe" }));
    };
    let recipe: crate::media::MediaRecipe = match serde_json::from_value(recipe_value.clone()) {
        Ok(r) => r,
        Err(e) => return Json(json!({ "ok": false, "code": "invalid", "error": format!("配方格式错误：{e}") })),
    };
    let items = ctx.rt.media().preflight(&recipe);
    Json(json!({ "ok": true, "data": { "items": items } }))
}

async fn media_jobs(State(ctx): State<Ctx>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(100);
    let statuses: Vec<&str> = q
        .get("status")
        .map(|s| s.split(',').map(str::trim).filter(|v| !v.is_empty()).collect())
        .unwrap_or_default();
    let filter = if statuses.is_empty() { None } else { Some(statuses.as_slice()) };
    match ctx.rt.media().store.list_jobs(filter, limit) {
        Ok(jobs) => Json(json!({ "ok": true, "data": jobs })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_job_create(State(ctx): State<Ctx>, Json(body): Json<Value>) -> Json<Value> {
    let Some(recipe_value) = body.get("recipe") else {
        return Json(json!({ "ok": false, "code": "invalid", "error": "缺少 recipe" }));
    };
    let mut recipe: crate::media::MediaRecipe = match serde_json::from_value(recipe_value.clone()) {
        Ok(r) => r,
        Err(e) => return Json(json!({ "ok": false, "code": "invalid", "error": format!("配方格式错误：{e}") })),
    };
    if let Err(e) = ctx.rt.media().resolve_submission_refs(&mut recipe) {
        return Json(json!({ "ok": false, "code": "invalid_ref", "error": e }));
    }
    let issues = ctx.rt.media().preflight(&recipe);
    if issues.iter().any(|i| i.level == "error") {
        return Json(json!({ "ok": false, "code": "preflight_failed", "error": "预检未通过", "data": { "issues": issues } }));
    }
    match ctx.rt.media().submit(recipe, "local", 0) {
        Ok(job) => Json(json!({ "ok": true, "data": job })),
        Err(crate::media::SubmitError::Invalid(issues)) => {
            Json(json!({ "ok": false, "code": "preflight_failed", "error": "预检未通过", "data": { "issues": issues } }))
        }
        Err(crate::media::SubmitError::Storage(e)) => Json(json!({ "ok": false, "code": "storage", "error": e })),
    }
}

async fn media_job_cancel(State(ctx): State<Ctx>, AxPath(id): AxPath<String>) -> Json<Value> {
    if !valid_short_id(&id) {
        return Json(json!({ "ok": false, "code": "not_found", "error": "任务不存在" }));
    }
    match ctx.rt.media().cancel(&id) {
        Ok(true) => Json(json!({ "ok": true })),
        Ok(false) => Json(json!({ "ok": false, "code": "not_found", "error": "任务无法取消或不存在" })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_job_retry(State(ctx): State<Ctx>, AxPath(id): AxPath<String>) -> Json<Value> {
    if !valid_short_id(&id) {
        return Json(json!({ "ok": false, "code": "not_found", "error": "任务不存在" }));
    }
    match ctx.rt.media().retry(&id) {
        Ok(true) => Json(json!({ "ok": true })),
        Ok(false) => Json(json!({ "ok": false, "code": "invalid", "error": "只有失败、取消或中断的任务可以重试" })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_job_log(State(ctx): State<Ctx>, AxPath(id): AxPath<String>) -> Json<Value> {
    if !valid_short_id(&id) {
        return Json(json!({ "ok": false, "code": "not_found", "error": "任务不存在" }));
    }
    let path = ctx.rt.paths().data_dir.join("logs").join("media").join(format!("{id}.log"));
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(200);
    Json(json!({ "ok": true, "data": { "log": lines[start..].join("\n") } }))
}

async fn media_queue_pause(State(ctx): State<Ctx>) -> Json<Value> {
    ctx.rt.media().pause_queue();
    Json(json!({ "ok": true, "data": ctx.rt.media().snapshot() }))
}

async fn media_queue_resume(State(ctx): State<Ctx>) -> Json<Value> {
    ctx.rt.media().resume_queue();
    Json(json!({ "ok": true, "data": ctx.rt.media().snapshot() }))
}

async fn media_gpu_yield(State(ctx): State<Ctx>) -> Json<Value> {
    match ctx.rt.media().yield_gpu() {
        Ok(()) => Json(json!({ "ok": true })),
        Err(code) => Json(json!({ "ok": false, "code": code, "error": "创作任务正在使用显卡" })),
    }
}

async fn media_outputs(State(ctx): State<Ctx>, Query(q): Query<HashMap<String, String>>) -> Json<Value> {
    let kind = q.get("kind").map(String::as_str).filter(|v| matches!(*v, "video" | "image"));
    let starred = q.get("starred").map(|v| v == "1" || v == "true").unwrap_or(false);
    let limit = q.get("limit").and_then(|v| v.parse::<usize>().ok()).unwrap_or(60);
    let offset = q.get("offset").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
    match ctx.rt.media().store.list_outputs(kind, starred, limit, offset) {
        Ok(rows) => Json(json!({ "ok": true, "data": rows })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_output_star(State(ctx): State<Ctx>, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Json<Value> {
    let starred = body.get("starred").and_then(Value::as_bool).unwrap_or(false);
    match ctx.rt.media().store.set_starred(&id, starred) {
        Ok(true) => Json(json!({ "ok": true })),
        Ok(false) => Json(json!({ "ok": false, "code": "not_found", "error": "作品不存在" })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_output_delete(State(ctx): State<Ctx>, AxPath(id): AxPath<String>) -> Json<Value> {
    match ctx.rt.media().delete_output(&id) {
        Ok(true) => Json(json!({ "ok": true })),
        Ok(false) => Json(json!({ "ok": false, "code": "not_found", "error": "作品不存在" })),
        Err(e) => Json(json!({ "ok": false, "error": e })),
    }
}

async fn media_output_export(State(ctx): State<Ctx>, AxPath(id): AxPath<String>, Json(body): Json<Value>) -> Json<Value> {
    let Some(dir) = body.get("dir").and_then(Value::as_str) else {
        return Json(json!({ "ok": false, "code": "invalid", "error": "缺少导出目录" }));
    };
    let Some(row) = ctx.rt.media().store.get_output(&id).ok().flatten() else {
        return Json(json!({ "ok": false, "code": "not_found", "error": "作品不存在" }));
    };
    let src = Path::new(&row.path);
    let Some(name) = src.file_name() else {
        return Json(json!({ "ok": false, "code": "invalid", "error": "作品文件路径无效" }));
    };
    let dest_dir = Path::new(dir);
    if !dest_dir.is_dir() {
        return Json(json!({ "ok": false, "code": "invalid", "error": "导出目录不存在" }));
    }
    let dest = dest_dir.join(name);
    match std::fs::copy(src, &dest) {
        Ok(_) => Json(json!({ "ok": true, "data": { "path": dest.to_string_lossy() } })),
        Err(e) => Json(json!({ "ok": false, "code": "io", "error": format!("导出失败：{e}") })),
    }
}

async fn media_output_file(State(ctx): State<Ctx>, AxPath(id): AxPath<String>) -> Response {
    let Some(row) = ctx.rt.media().store.get_output(&id).ok().flatten() else {
        return (StatusCode::NOT_FOUND, "not found").into_response();
    };
    let path = PathBuf::from(&row.path);
    if !path.is_file() {
        return (StatusCode::NOT_FOUND, "file missing").into_response();
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "read failed").into_response();
    };
    let mime = match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("jpg") | Some("jpeg") => "image/jpeg",
        _ => "image/png",
    };
    ([(header::CONTENT_TYPE, mime)], Body::from(bytes)).into_response()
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
