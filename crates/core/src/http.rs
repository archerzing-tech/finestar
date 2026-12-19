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
        .route("/api/lan/firewall/fix", post(fix_lan_firewall))
        .route("/api/remote", post(remote))
        .route("/api/apikey", post(apikey))
        .route("/api/autostart", get(get_autostart).post(set_autostart))
        .route("/api/config", get(get_config).put(set_config))
        .route("/api/stats", get(stats))
        .route("/api/logs", get(logs))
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
        .route("/api/updates", get(updates))
        .route("/api/app/update", get(app_update))
        .route("/api/app/update/apply", post(app_update_apply))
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
        return match ctx
            .rt
            .downloads()
            .start_strata(&model, &dir, &cfg.hf_endpoint, &cfg.strata_bin)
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
    match crate::dialog::pick_folder(initial).await {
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

async fn install_strata(State(ctx): State<Ctx>) -> Json<Value> {
    let github_mirror = ctx.rt.config().github_mirror;
    let started = crate::install::claim_install(
        crate::install::COMPONENT_STRATA,
        "获取 Strata 安装脚本",
    );
    if started {
        let rt = ctx.rt.clone();
        // Run detached from the HTTP request so page switches never cancel the download/install.
        tokio::spawn(async move {
            let was_running = rt.snapshot().state == "available";
            let _ = rt.stop_service().await;
            let result = crate::install::install_strata(&github_mirror).await;
            if result.is_ok() {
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
            let github_mirror = ctx.rt.config().github_mirror;
            let started = crate::install::claim_install(
                crate::install::COMPONENT_LLAMA,
                "获取 llama.cpp 最新版本",
            );
            if started {
                let rt = ctx.rt.clone();
                tokio::spawn(async move {
                    let data_dir = rt.paths().data_dir.clone();
                    let result = crate::install::install_llamacpp(&github_mirror, &data_dir).await;
                    if result.is_ok() {
                        let mut cfg = rt.config();
                        let resolved = crate::engines::resolve_llama_bin("llama-server", Some(&data_dir));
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

async fn app_update_apply(State(ctx): State<Ctx>) -> Json<Value> {
    let mirror = ctx.rt.config().github_mirror;
    let info = crate::updater::check(&mirror).await;
    if !info.available {
        return Json(json!({ "ok": false, "error": info.error.unwrap_or_else(|| "已是最新版本".into()) }));
    }
    let staged = match crate::updater::stage(&info, &ctx.rt.data_dir(), &mirror).await {
        Ok(p) => p,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    let install_dir = match crate::updater::install_dir() {
        Ok(p) => p,
        Err(e) => return Json(json!({ "ok": false, "error": e })),
    };
    match crate::updater::spawn_apply(&install_dir, &staged) {
        Ok(()) => Json(json!({ "ok": true, "restart": true, "version": info.latest_version })),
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
