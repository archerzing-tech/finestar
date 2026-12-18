use crate::config::AppConfig;
use crate::downloads::DownloadManager;
use crate::engines::{self, EngineKind, EngineProvider};
use crate::gateway::{router as gateway_router, AuthSettings, GatewayState};
use crate::live::{LiveMetrics, LiveSnapshot};
use crate::logs::{LogHub, LogRow};
use crate::models::{self, LocalModel, ModelScan};
use crate::providers::strata::{self, StrataProvider};
use crate::providers::tailscale::{TailscaleProvider, TailscaleStatus};
use crate::secrets::{generate_key, mask_key, SecretFile, Secrets};
use crate::service::{ServiceEvent, ServiceMachine, ServiceState};
use crate::telemetry::{
    start_writer, HealthSample, RequestRow, StatsTotals, TelemetryHandle, TelemetryStore,
};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::process::Child;
use tokio::sync::{oneshot, Mutex as AsyncMutex};

#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub db_path: PathBuf,
    pub config_path: PathBuf,
    pub secrets_path: PathBuf,
    pub logs_path: PathBuf,
    pub logs_dir: PathBuf,
}

impl AppPaths {
    pub fn under(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        Self {
            db_path: root.join("telemetry.sqlite"),
            config_path: root.join("config.json"),
            secrets_path: root.join("secrets.json"),
            logs_path: root.join("finestar.jsonl"),
            logs_dir: root.join("logs"),
            data_dir: root,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ResourcesView {
    pub gpu_pct: Option<f64>,
    pub memory_used_gb: Option<f64>,
    pub memory_total_gb: Option<f64>,
    pub context_tokens: Option<u32>,
    pub context_max: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteView {
    pub enabled: bool,
    pub state: String,
    pub detail: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub state: String,
    pub host_name: String,
    pub platform: String,
    pub version: String,
    pub model_name: String,
    pub model_path: Option<String>,
    pub uptime_seconds: Option<u64>,
    pub local_base_url: String,
    pub remote_base_url: Option<String>,
    pub remote: RemoteView,
    pub api_key_required: bool,
    pub api_key_preview: Option<String>,
    pub autostart_app: bool,
    pub autostart_service: bool,
    pub public_enabled: bool,
    pub live: Option<LiveSnapshot>,
    pub resources: Option<ResourcesView>,
    pub recent_requests: Vec<RequestRow>,
    pub logs: Vec<LogRow>,
    pub error: Option<String>,
    pub start_elapsed_secs: Option<u64>,
}

struct RunningService {
    child: Option<Child>,
    gateway_shutdown: Option<oneshot::Sender<()>>,
    remote_shutdown: Option<oneshot::Sender<()>>,
    health_shutdown: Option<oneshot::Sender<()>>,
    started_at: Instant,
    run_id: String,
    upstream_healthy: Arc<AtomicBool>,
}

pub struct AppRuntime {
    paths: AppPaths,
    config: RwLock<AppConfig>,
    machine: Mutex<ServiceMachine>,
    auth: Arc<RwLock<AuthSettings>>,
    live: Arc<LiveMetrics>,
    telemetry: TelemetryStore,
    telemetry_tx: TelemetryHandle,
    logs: LogHub,
    secrets: Mutex<Secrets>,
    secret_file: SecretFile,
    http: reqwest::Client,
    running: Mutex<Option<RunningService>>,
    remote: Arc<RwLock<RemoteView>>,
    remote_url: Arc<RwLock<Option<String>>>,
    last_error: Mutex<Option<String>>,
    start_begin: Mutex<Option<Instant>>,
    op_lock: AsyncMutex<()>,
    downloads: DownloadManager,
    host_name: String,
    platform: String,
}

fn host_name() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| {
            std::fs::read_to_string("/etc/hostname")
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        })
        .unwrap_or_else(|| "studio-mac".into())
}

fn platform_name() -> String {
    match std::env::consts::OS {
        "macos" => "macOS".into(),
        "linux" => "Linux".into(),
        "windows" => "Windows".into(),
        other => other.into(),
    }
}

fn new_run_id() -> String {
    use rand::RngCore;
    let mut buf = [0u8; 4];
    rand::thread_rng().fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{:02x}", b)).collect()
}

impl AppRuntime {
    pub fn bootstrap(paths: AppPaths) -> Result<Self, String> {
        std::fs::create_dir_all(&paths.data_dir).map_err(|e| format!("无法创建数据目录：{e}"))?;
        std::fs::create_dir_all(&paths.logs_dir).map_err(|e| format!("无法创建日志目录：{e}"))?;

        let mut cfg = std::fs::read(&paths.config_path)
            .ok()
            .and_then(|b| serde_json::from_slice::<AppConfig>(&b).ok())
            .unwrap_or_default()
            .sanitize();

        let secret_file = SecretFile::new(paths.secrets_path.clone());
        let mut secrets = secret_file.load();
        if secrets.internal_key.as_deref().filter(|k| !k.is_empty()).is_none() {
            secrets.internal_key = Some(generate_key());
            secret_file.save(&secrets)?;
        }
        if cfg.internal_api_key.is_none() {
            cfg.internal_api_key = secrets.internal_key.clone();
        }

        let (telemetry, telemetry_tx) = start_writer(&paths.db_path).map_err(|e| format!("无法打开计量库：{e}"))?;
        let auth = Arc::new(RwLock::new(AuthSettings {
            required: cfg.api_key_required && secrets.api_key.is_some(),
            expected: secrets.api_key.clone(),
        }));
        let logs = LogHub::new(paths.logs_path.clone());
        let downloads = DownloadManager::new(&paths.data_dir);
        let remote = if cfg.remote_enabled {
            RemoteView { enabled: true, state: "paused".into(), detail: Some("随服务启动恢复入口".into()) }
        } else {
            RemoteView { enabled: false, state: "off".into(), detail: None }
        };
        let runtime = Self {
            paths: paths.clone(),
            config: RwLock::new(cfg),
            machine: Mutex::new(ServiceMachine::new()),
            auth,
            live: Arc::new(LiveMetrics::default()),
            telemetry,
            telemetry_tx,
            logs,
            secrets: Mutex::new(secrets),
            secret_file,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(30))
                .connect_timeout(Duration::from_secs(3))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new()),
            running: Mutex::new(None),
            remote: Arc::new(RwLock::new(remote)),
            remote_url: Arc::new(RwLock::new(None)),
            last_error: Mutex::new(None),
            start_begin: Mutex::new(None),
            op_lock: AsyncMutex::new(()),
            downloads,
            host_name: host_name(),
            platform: platform_name(),
        };
        if !paths.config_path.exists() {
            let _ = runtime.persist_config(&runtime.config.read().unwrap().clone());
        }
        runtime.logs.log("INFO", "app", "APP_START", format!("version={}", crate::APP_VERSION));
        Ok(runtime)
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    pub fn config(&self) -> AppConfig {
        self.config.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn downloads(&self) -> &DownloadManager {
        &self.downloads
    }

    /// Folder where downloaded models are stored: the configured `models_dir`
    /// when set, otherwise the LocModel models folder when LocModel is installed.
    pub fn effective_models_dir(&self) -> Option<PathBuf> {
        let cfg = self.config();
        let configured = cfg.models_dir.trim();
        if !configured.is_empty() {
            return Some(PathBuf::from(configured));
        }
        models::locmodel_data_dir()
            .as_deref()
            .and_then(models::locmodel_models_dir)
    }

    fn current_model(&self, cfg: &AppConfig) -> Option<LocalModel> {
        let scan = self.list_models();
        let manual_path = cfg.model_path.trim();
        let manual_profile = cfg.model_profile.trim();
        scan.models
            .into_iter()
            .find(|m| {
                (!cfg.model_id.trim().is_empty() && m.id == cfg.model_id.trim())
                    || (!manual_profile.is_empty() && m.profile.as_deref() == Some(manual_profile))
                    || (!manual_path.is_empty() && m.path == manual_path)
            })
    }

    fn engine_kind_for(&self, cfg: &AppConfig, model: Option<&LocalModel>) -> Result<EngineKind, String> {
        if let Some(model) = model {
            return engines::resolve_engine(model, cfg);
        }
        let preferred = cfg.engine.trim().to_ascii_lowercase();
        match preferred.as_str() {
            "strata" => Ok(EngineKind::Strata),
            "llama.cpp" | "llamacpp" => Ok(EngineKind::LlamaCpp),
            "maya" => Ok(EngineKind::Maya),
            _ => {
                let path = cfg.model_path.trim();
                if !cfg.model_profile.trim().is_empty() {
                    Ok(EngineKind::Strata)
                } else if path.to_ascii_lowercase().ends_with(".maya") {
                    Ok(EngineKind::Maya)
                } else {
                    Ok(EngineKind::LlamaCpp)
                }
            }
        }
    }

    fn persist_config(&self, cfg: &AppConfig) -> Result<(), String> {
        let json = serde_json::to_vec_pretty(cfg).map_err(|e| format!("无法序列化配置：{e}"))?;
        std::fs::write(&self.paths.config_path, json).map_err(|e| format!("无法写入配置：{e}"))
    }

    fn gateway_state(&self, source: &'static str, cfg: &AppConfig) -> GatewayState {
        let internal = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).internal_key.clone();
        GatewayState::new(source, cfg.upstream_url.clone())
            .with_auth(self.auth.clone())
            .with_telemetry(self.telemetry_tx.clone())
            .with_live(self.live.clone())
            .with_internal_key(internal)
    }

    pub fn snapshot(&self) -> Snapshot {
        let cfg = self.config();
        let secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let state = self.machine.lock().unwrap_or_else(|e| e.into_inner()).state();
        let running_guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let uptime_seconds = running_guard.as_ref().map(|r| r.started_at.elapsed().as_secs());
        let is_up = running_guard.is_some() && matches!(state, ServiceState::Available | ServiceState::LoadingModel);
        let live = if is_up { Some(self.live.snapshot()) } else { None };
        let resources = if is_up { Some(ResourcesView::default()) } else { None };
        let remote = self.remote.read().unwrap_or_else(|e| e.into_inner()).clone();
        let remote_base_url = if remote.state == "on" {
            self.remote_url.read().unwrap_or_else(|e| e.into_inner()).clone()
        } else {
            None
        };
        let start_elapsed_secs = if matches!(state, ServiceState::Preparing | ServiceState::Starting | ServiceState::LoadingModel) {
            self.start_begin.lock().unwrap_or_else(|e| e.into_inner()).map(|t| t.elapsed().as_secs())
        } else {
            None
        };
        Snapshot {
            state: state.as_str().to_string(),
            host_name: self.host_name.clone(),
            platform: self.platform.clone(),
            version: crate::APP_VERSION.to_string(),
            model_name: cfg.model_name.clone(),
            model_path: if cfg.model_path.trim().is_empty() { None } else { Some(cfg.model_path.clone()) },
            uptime_seconds,
            local_base_url: cfg.local_base_url(),
            remote_base_url,
            remote,
            api_key_required: cfg.api_key_required && secrets.api_key.is_some(),
            api_key_preview: secrets.api_key.as_deref().map(mask_key),
            autostart_app: cfg.autostart_app,
            autostart_service: cfg.autostart_service,
            public_enabled: false,
            live,
            resources,
            recent_requests: self.telemetry.recent_requests(12).unwrap_or_default(),
            logs: self.logs.recent(50),
            error: self.last_error.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            start_elapsed_secs,
        }
    }

    fn fail_start(&self, message: String) -> Result<Snapshot, String> {
        *self.start_begin.lock().unwrap_or_else(|e| e.into_inner()) = None;
        {
            let mut m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
            let _ = m.apply(ServiceEvent::StartFailed);
        }
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(message.clone());
        self.logs.log("ERROR", "app", "SERVICE_START_FAILED", message.clone());
        Err(message)
    }

    fn reset_remote_idle(&self, enabled: bool) {
        let mut r = self.remote.write().unwrap_or_else(|e| e.into_inner());
        *r = if enabled {
            RemoteView { enabled: true, state: "paused".into(), detail: Some("随服务启动恢复入口".into()) }
        } else {
            RemoteView { enabled: false, state: "off".into(), detail: None }
        };
    }

    pub async fn start_service(&self) -> Result<Snapshot, String> {
        let _guard = self.op_lock.lock().await;
        {
            let m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
            let st = m.state();
            let has_running = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
            if has_running && matches!(st, ServiceState::Available | ServiceState::LoadingModel | ServiceState::Preparing | ServiceState::Stopping) {
                return Ok(self.snapshot());
            }
        }
        let cfg = self.config();
        if cfg.model_path.trim().is_empty() {
            let msg = "尚未选择模型文件，请先在设置中配置模型路径".to_string();
            *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
            self.logs.log("WARN", "app", "SERVICE_NO_MODEL", msg.clone());
            return Err(msg);
        }
        let current_model = self.current_model(&cfg);
        let kind = match self.engine_kind_for(&cfg, current_model.as_ref()) {
            Ok(k) => k,
            Err(msg) => {
                *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
                self.logs.log("WARN", "app", "SERVICE_ENGINE_UNSUPPORTED", msg.clone());
                return Err(msg);
            }
        };
        if kind == EngineKind::Strata && cfg.model_profile.trim().is_empty() {
            let msg = "所选模型缺少 Strata 运行配置（profile），请选择 Strata 模型或先导入模型".to_string();
            *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
            self.logs.log("WARN", "app", "SERVICE_NO_MODEL_PROFILE", msg.clone());
            return Err(msg);
        }
        if !cfg.model_profile.trim().is_empty() && !Path::new(cfg.model_profile.trim()).is_file() {
            let msg = format!("{} 运行配置不存在：{}", kind.label(), cfg.model_profile.trim());
            *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
            self.logs.log("WARN", "app", "SERVICE_NO_MODEL_PROFILE", msg.clone());
            return Err(msg);
        }
        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.live.reset();
        *self.start_begin.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
        {
            let mut m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
            let _ = m.apply(ServiceEvent::StartRequested);
        }
        let run_id = new_run_id();
        self.logs.log("INFO", "app", "SERVICE_STARTING", format!("run={run_id}"));

        let provider = EngineProvider::new(kind, &cfg, Some(&self.paths.data_dir));
        let probe = provider.probe().await;
        if !probe.available {
            let detail = probe.detail.unwrap_or_else(|| format!("未找到 {} 可执行文件", kind.label()));
            let msg = format!("{} 不可用：{detail}", kind.label());
            self.logs.log("ERROR", kind.as_str(), "ENGINE_NOT_FOUND", msg.clone());
            return self.fail_start(msg);
        }
        if let Some(version) = probe.version {
            self.logs.log("INFO", kind.as_str(), "ENGINE_PROBED", version);
        }

        let local_listener = match tokio::net::TcpListener::bind(cfg.local_addr()).await {
            Ok(l) => l,
            Err(e) => {
                let msg = format!("无法监听本机端口 {}：{e}", cfg.local_port);
                return self.fail_start(msg);
            }
        };
        let local_gw = self.gateway_state("local", &cfg);
        let (gateway_shutdown, gateway_rx) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = axum::serve(local_listener, gateway_router(local_gw))
                .with_graceful_shutdown(async move {
                    let _ = gateway_rx.await;
                })
                .await;
        });
        {
            let mut m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
            let _ = m.apply(ServiceEvent::GatewayReady);
        }

        let args = provider.expanded_args(
            &cfg.model_path,
            &cfg.model_profile,
            &strata::upstream_port(&cfg.upstream_url),
            &cfg.model_name,
        );
        let log_path = engines::log_path(&self.paths.logs_dir, kind, &run_id);
        let internal_key = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).internal_key.clone();
        let mut child = match provider.spawn(
            &args,
            &log_path,
            internal_key.as_deref(),
            Some(cfg.hf_endpoint.as_str()),
        ) {
            Ok(c) => c,
            Err(e) => {
                let _ = gateway_shutdown.send(());
                return self.fail_start(e);
            }
        };

        let deadline = Instant::now() + Duration::from_secs(cfg.startup_timeout_secs.max(1));
        let mut ready = false;
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                let _ = gateway_shutdown.send(());
                let msg = format!("{} 进程提前退出（{status}），详见 {}", kind.label(), log_path.display());
                return self.fail_start(msg);
            }
            if engines::upstream_ok(&self.http, &cfg.upstream_url).await.is_some() {
                ready = true;
                break;
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
        if !ready {
            let _ = gateway_shutdown.send(());
            let _ = child.kill().await;
            let _ = child.wait().await;
            let msg = format!("{} 在 {} 秒内未就绪", kind.label(), cfg.startup_timeout_secs);
            self.logs.log("ERROR", kind.as_str(), "ENGINE_START_TIMEOUT", msg.clone());
            return self.fail_start(msg);
        }
        *self.start_begin.lock().unwrap_or_else(|e| e.into_inner()) = None;
        {
            let mut m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
            let _ = m.apply(ServiceEvent::ModelLoaded);
        }
        self.logs.log(
            "INFO",
            kind.as_str(),
            "ENGINE_STARTED",
            format!("engine={} pid={:?} model={}", kind.as_str(), child.id(), cfg.model_name),
        );

        let mut remote_shutdown: Option<oneshot::Sender<()>> = None;
        let mut remote_url: Option<String> = None;
        if cfg.remote_enabled {
            let ts = TailscaleProvider::new(cfg.tailscale_bin.clone());
            // Tailscale is optional: never let a missing/unready Tailscale block or
            // delay local service startup. Only try the remote entry when it is ready.
            let ts_status = tokio::time::timeout(Duration::from_secs(2), ts.status())
                .await
                .unwrap_or_default();
            if !ts_status.ready() {
                let msg = ts_status
                    .detail
                    .unwrap_or_else(|| "Tailscale 未安装或未登录，远程入口未开启".into());
                self.logs.log("WARN", "tailscale", "TS_UNAVAILABLE", msg.clone());
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                    enabled: true,
                    state: "unavailable".into(),
                    detail: Some(msg),
                };
            } else {
            match tokio::net::TcpListener::bind(cfg.remote_ingress_addr()).await {
                Err(e) => {
                    let msg = format!("无法监听远程入口端口 {}：{e}", cfg.remote_ingress_port);
                    self.logs.log("ERROR", "tailscale", "TS_INGRESS_BIND_FAILED", msg.clone());
                    *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                        enabled: true,
                        state: "unavailable".into(),
                        detail: Some(msg),
                    };
                }
                Ok(listener) => {
                    let remote_gw = self.gateway_state("tailnet", &cfg);
                    let (tx, rx) = oneshot::channel::<()>();
                    tokio::spawn(async move {
                        let _ = axum::serve(listener, gateway_router(remote_gw))
                            .with_graceful_shutdown(async move {
                                let _ = rx.await;
                            })
                            .await;
                    });
                    match ts.serve_on(cfg.serve_port, cfg.remote_ingress_port).await {
                        Ok(()) => {
                            let status = ts.status().await;
                            if let Some(dns) = status.dns_name.clone() {
                                remote_url = Some(format!("https://{}:{}/v1", dns, cfg.serve_port));
                                remote_shutdown = Some(tx);
                                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                                    enabled: true,
                                    state: "on".into(),
                                    detail: Some(format!("Serve · 端口 {}", cfg.serve_port)),
                                };
                                self.logs.log("INFO", "tailscale", "TS_SERVE_ON", format!("port={} ingress={}", cfg.serve_port, cfg.remote_ingress_port));
                            } else {
                                let _ = tx.send(());
                                let msg = "无法读取 Tailscale 设备名".to_string();
                                self.logs.log("ERROR", "tailscale", "TS_SERVE_FAILED", msg.clone());
                                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                                    enabled: true,
                                    state: "unavailable".into(),
                                    detail: Some(msg),
                                };
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(());
                            self.logs.log("ERROR", "tailscale", "TS_SERVE_FAILED", e.clone());
                            *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                                enabled: true,
                                state: "unavailable".into(),
                                detail: Some(e),
                            };
                        }
                    }
                }
            }
            }
        } else {
            *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView { enabled: false, state: "off".into(), detail: None };
        }
        *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = remote_url;

        let (health_shutdown, mut health_rx) = oneshot::channel::<()>();
        let telemetry = self.telemetry.clone();
        let http = self.http.clone();
        let upstream = cfg.upstream_url.clone();
        let remote_view = self.remote.clone();
        let upstream_healthy = Arc::new(AtomicBool::new(true));
        let healthy_flag = upstream_healthy.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            loop {
                tokio::select! {
                    _ = &mut health_rx => break,
                    _ = interval.tick() => {
                        let latency = engines::upstream_ok(&http, &upstream).await;
                        let ok = latency.is_some();
                        healthy_flag.store(ok, Ordering::Relaxed);
                        let remote_ok = {
                            let r = remote_view.read().unwrap_or_else(|e| e.into_inner());
                            r.enabled && r.state == "on"
                        };
                        let _ = telemetry.record_health(&HealthSample {
                            ts_ms: Utc::now().timestamp_millis(),
                            gateway_ok: true,
                            strata_ok: ok,
                            model_loaded: ok,
                            probe_ok: ok,
                            probe_latency_ms: latency,
                            remote_entry_ok: remote_ok,
                            note: None,
                        });
                    }
                }
            }
        });

        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(RunningService {
            child: Some(child),
            gateway_shutdown: Some(gateway_shutdown),
            remote_shutdown,
            health_shutdown: Some(health_shutdown),
            started_at: Instant::now(),
            run_id: run_id.clone(),
            upstream_healthy,
        });
        self.logs.log(
            "INFO",
            "app",
            "SERVICE_AVAILABLE",
            format!("local={} run={run_id}", cfg.local_base_url()),
        );
        Ok(self.snapshot())
    }

    pub async fn stop_service(&self) -> Result<Snapshot, String> {
        let _guard = self.op_lock.lock().await;
        let cfg = self.config();
        let running = self.running.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(running) = running else {
            let mut m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
            if matches!(m.state(), ServiceState::Unavailable) {
                let _ = m.apply(ServiceEvent::StopRequested);
                let _ = m.apply(ServiceEvent::Stopped);
            }
            return Ok(self.snapshot());
        };
        {
            let mut m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
            let _ = m.apply(ServiceEvent::StopRequested);
        }
        self.logs.log("INFO", "app", "SERVICE_STOPPING", format!("run={}", running.run_id));
        let remote_on = { self.remote.read().unwrap_or_else(|e| e.into_inner()).state == "on" };
        if remote_on {
            let ts = TailscaleProvider::new(cfg.tailscale_bin.clone());
            if let Err(e) = ts.serve_off(cfg.serve_port).await {
                self.logs.log("WARN", "tailscale", "TS_SERVE_OFF_FAILED", e);
            }
        }
        if let Some(tx) = running.health_shutdown {
            let _ = tx.send(());
        }
        if let Some(tx) = running.remote_shutdown {
            let _ = tx.send(());
        }
        if let Some(tx) = running.gateway_shutdown {
            let _ = tx.send(());
        }
        if let Some(mut child) = running.child {
            let _ = child.kill().await;
            let _ = child.wait().await;
        }
        running.upstream_healthy.store(false, Ordering::Relaxed);
        self.live.reset();
        *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = None;
        self.reset_remote_idle(cfg.remote_enabled);
        {
            let mut m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
            if m.state() == ServiceState::Stopping {
                let _ = m.apply(ServiceEvent::Stopped);
            }
        }
        self.logs.log("INFO", "app", "SERVICE_STOPPED", format!("run={}", running.run_id));
        Ok(self.snapshot())
    }

    pub async fn set_remote_enabled(&self, enabled: bool) -> Result<Snapshot, String> {
        let _guard = self.op_lock.lock().await;
        let mut cfg = self.config();
        let ts = TailscaleProvider::new(cfg.tailscale_bin.clone());
        if enabled {
            let status = ts.status().await;
            if !status.ready() {
                let msg = status.detail.unwrap_or_else(|| "Tailscale 未运行或未登录".into());
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                    enabled: false,
                    state: "unavailable".into(),
                    detail: Some(msg.clone()),
                };
                *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
                self.logs.log("WARN", "tailscale", "TS_UNAVAILABLE", msg.clone());
                return Err(msg);
            }
            let is_running = {
                let st = self.machine.lock().unwrap_or_else(|e| e.into_inner()).state();
                st == ServiceState::Available && self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            };
            if is_running {
                let listener = match tokio::net::TcpListener::bind(cfg.remote_ingress_addr()).await {
                    Ok(l) => l,
                    Err(e) => {
                        let msg = format!("无法监听远程入口端口 {}：{e}", cfg.remote_ingress_port);
                        *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
                        return Err(msg);
                    }
                };
                let remote_gw = self.gateway_state("tailnet", &cfg);
                let (tx, rx) = oneshot::channel::<()>();
                tokio::spawn(async move {
                    let _ = axum::serve(listener, gateway_router(remote_gw))
                        .with_graceful_shutdown(async move {
                            let _ = rx.await;
                        })
                        .await;
                });
                if let Err(e) = ts.serve_on(cfg.serve_port, cfg.remote_ingress_port).await {
                    let _ = tx.send(());
                    *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                        enabled: false,
                        state: "unavailable".into(),
                        detail: Some(e.clone()),
                    };
                    *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.clone());
                    self.logs.log("ERROR", "tailscale", "TS_SERVE_FAILED", e.clone());
                    return Err(e);
                }
                if let Some(running) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    if let Some(old) = running.remote_shutdown.replace(tx) {
                        let _ = old.send(());
                    }
                }
                if let Some(dns) = status.dns_name.clone() {
                    *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = Some(format!("https://{}:{}/v1", dns, cfg.serve_port));
                }
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                    enabled: true,
                    state: "on".into(),
                    detail: Some(format!("Serve · 端口 {}", cfg.serve_port)),
                };
                self.logs.log("INFO", "tailscale", "TS_SERVE_ON", format!("port={} ingress={}", cfg.serve_port, cfg.remote_ingress_port));
            } else {
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                    enabled: true,
                    state: "paused".into(),
                    detail: Some("随服务启动恢复入口".into()),
                };
            }
            cfg.remote_enabled = true;
            self.persist_config(&cfg)?;
            *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        } else {
            let remote_on = { self.remote.read().unwrap_or_else(|e| e.into_inner()).state == "on" };
            if remote_on {
                if let Err(e) = ts.serve_off(cfg.serve_port).await {
                    self.logs.log("WARN", "tailscale", "TS_SERVE_OFF_FAILED", e);
                }
            }
            if let Some(running) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                if let Some(tx) = running.remote_shutdown.take() {
                    let _ = tx.send(());
                }
            }
            *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = None;
            *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView { enabled: false, state: "off".into(), detail: None };
            cfg.remote_enabled = false;
            self.persist_config(&cfg)?;
            self.logs.log("INFO", "tailscale", "TS_SERVE_OFF", format!("port={}", cfg.serve_port));
            *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        }
        Ok(self.snapshot())
    }

    pub fn update_config(&self, next: AppConfig) -> Result<Snapshot, String> {
        let old = self.config();
        let next = next.sanitize();
        self.persist_config(&next)?;
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = next.clone();
        if old.remote_enabled != next.remote_enabled {
            let running = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
            if !running {
                self.reset_remote_idle(next.remote_enabled);
            }
        }
        if old.local_port != next.local_port && self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            self.logs.log("WARN", "app", "CONFIG_RESTART_REQUIRED", "端口变更将在下次启动服务时生效");
        }
        self.logs.log("INFO", "app", "CONFIG_SAVED", "settings updated");
        Ok(self.snapshot())
    }

    pub fn set_api_key(&self, enabled: bool) -> Result<Snapshot, String> {
        let mut secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut cfg = self.config();
        if enabled {
            if secrets.api_key.as_deref().filter(|k| !k.is_empty()).is_none() {
                secrets.api_key = Some(generate_key());
            }
        } else {
            secrets.api_key = None;
        }
        self.secret_file.save(&secrets)?;
        *self.secrets.lock().unwrap_or_else(|e| e.into_inner()) = secrets.clone();
        cfg.api_key_required = enabled;
        self.persist_config(&cfg)?;
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        {
            let mut a = self.auth.write().unwrap_or_else(|e| e.into_inner());
            a.required = enabled;
            a.expected = secrets.api_key.clone();
        }
        self.logs.log(
            "INFO",
            "app",
            if enabled { "API_KEY_ENABLED" } else { "API_KEY_DISABLED" },
            "api key updated",
        );
        Ok(self.snapshot())
    }

    pub fn rotate_api_key(&self) -> Result<String, String> {
        let mut secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let key = generate_key();
        secrets.api_key = Some(key.clone());
        self.secret_file.save(&secrets)?;
        *self.secrets.lock().unwrap_or_else(|e| e.into_inner()) = secrets.clone();
        {
            let mut a = self.auth.write().unwrap_or_else(|e| e.into_inner());
            a.expected = Some(key.clone());
            if self.config().api_key_required {
                a.required = true;
            }
        }
        self.logs.log("INFO", "app", "API_KEY_ROTATED", "api key rotated");
        Ok(key)
    }

    pub fn set_autostart(&self, enabled: bool) -> Result<Snapshot, String> {
        crate::autostart::set_enabled(enabled)?;
        let mut cfg = self.config();
        cfg.autostart_app = enabled;
        self.persist_config(&cfg)?;
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        self.logs.log(
            "INFO",
            "autostart",
            if enabled { "AUTOSTART_ENABLED" } else { "AUTOSTART_DISABLED" },
            "login launch updated",
        );
        Ok(self.snapshot())
    }

    pub fn autostart_enabled(&self) -> bool {
        crate::autostart::is_enabled()
    }

    pub async fn maybe_autostart_service(&self) {
        let cfg = self.config();
        if !cfg.autostart_service {
            return;
        }
        if cfg.model_path.trim().is_empty() {
            return;
        }
        if self.machine.lock().unwrap_or_else(|e| e.into_inner()).state() != ServiceState::Unprepared
            && self.machine.lock().unwrap_or_else(|e| e.into_inner()).state() != ServiceState::Stopped
        {
            return;
        }
        self.logs.log("INFO", "autostart", "AUTOSTART_SERVICE", "starting service on launch");
        if let Err(e) = self.start_service().await {
            self.logs.log("ERROR", "autostart", "AUTOSTART_SERVICE_FAILED", e);
        }
    }

    pub fn raw_api_key(&self) -> Option<String> {
        self.secrets.lock().unwrap_or_else(|e| e.into_inner()).api_key.clone()
    }

    pub async fn tailscale_status(&self) -> TailscaleStatus {
        let cfg = self.config();
        TailscaleProvider::new(cfg.tailscale_bin).status().await
    }

    pub async fn strata_probe(&self) -> strata::StrataProbe {
        let cfg = self.config();
        StrataProvider::new(cfg.strata_bin, cfg.strata_args).probe().await
    }

    pub async fn engine_probes(&self) -> Vec<engines::EngineProbe> {
        let cfg = self.config();
        let mut out = Vec::new();
        for kind in [EngineKind::Strata, EngineKind::LlamaCpp, EngineKind::Maya] {
            let provider = EngineProvider::new(kind, &cfg, Some(&self.paths.data_dir));
            out.push(provider.probe().await);
        }
        out
    }

    /// Discover locally installed models (Strata run configs + LocModel models folder).
    pub fn list_models(&self) -> ModelScan {
        let cfg = self.config();
        let locmodel_dir = models::locmodel_data_dir();
        let locmodel_models_dir = locmodel_dir.as_deref().and_then(models::locmodel_models_dir);
        let configured_dir = cfg.models_dir.trim();
        let models_dir = if configured_dir.is_empty() {
            locmodel_models_dir
        } else {
            Some(PathBuf::from(configured_dir))
        };
        let gguf_source = if configured_dir.is_empty() { "locmodel" } else { "custom" };
        let strata_dir = models::strata_data_dir();
        let mut scan = models::scan_library(models_dir.as_deref(), strata_dir.as_deref(), gguf_source);
        scan.locmodel_dir = locmodel_dir.map(|p| models::path_display(&p));
        scan.models.extend(models::discover_maya_models());
        scan.models.sort_by(|a, b| {
            b.ready
                .cmp(&a.ready)
                .then_with(|| a.name.cmp(&b.name))
        });
        for model in scan.models.iter_mut() {
            model.launchable = match model.engine.as_str() {
                "llama.cpp" => true,
                _ => model.profile.is_some(),
            };
        }

        // Keep a manually entered model visible even when no scanner found it.
        let manual_path = cfg.model_path.trim();
        let manual_profile = cfg.model_profile.trim();
        if !manual_path.is_empty() {
            let known = scan.models.iter().any(|m| {
                m.path == manual_path
                    || (!manual_profile.is_empty() && m.profile.as_deref() == Some(manual_profile))
            });
            if !known {
                let p = Path::new(manual_path);
                let meta = std::fs::metadata(p).ok();
                let name = if cfg.model_name.trim().is_empty() {
                    p.file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or(manual_path)
                        .to_string()
                } else {
                    cfg.model_name.trim().to_string()
                };
                let profile = if manual_profile.is_empty() {
                    None
                } else {
                    Some(manual_profile.to_string())
                };
                let is_strata = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .map(|e| e.eq_ignore_ascii_case("strata"))
                    .unwrap_or(false);
                let engine = if cfg.engine.eq_ignore_ascii_case("maya") || profile.as_deref().map(|pr| pr.to_ascii_lowercase().contains("maya")).unwrap_or(false) {
                    "maya"
                } else if is_strata || profile.is_some() {
                    "strata"
                } else {
                    "llama.cpp"
                };
                scan.models.push(LocalModel {
                    id: format!("manual:{manual_path}"),
                    name,
                    format: if engine == "maya" { "maya".into() } else if is_strata || engine == "strata" { "strata".into() } else { "gguf".into() },
                    quant: models::extract_quant(manual_path),
                    size_bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    path: manual_path.to_string(),
                    profile: profile.clone(),
                    source: "manual".into(),
                    engine: engine.into(),
                    ready: p.exists(),
                    launchable: engine == "llama.cpp" || profile.is_some(),
                    modified_at: meta
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64),
                });
            }
        }

        scan.selected_id = if !cfg.model_id.trim().is_empty()
            && scan.models.iter().any(|m| m.id == cfg.model_id)
        {
            Some(cfg.model_id.clone())
        } else {
            scan.models
                .iter()
                .find(|m| {
                    (!manual_profile.is_empty() && m.profile.as_deref() == Some(manual_profile))
                        || (!manual_path.is_empty() && m.path == manual_path)
                })
                .map(|m| m.id.clone())
        };
        scan
    }

    /// Select a model from the local library as the current model.
    pub fn select_model(&self, id: &str) -> Result<Snapshot, String> {
        let scan = self.list_models();
        let model = scan
            .models
            .into_iter()
            .find(|m| m.id == id)
            .ok_or_else(|| format!("未找到模型：{id}"))?;
        if !model.ready {
            return Err(format!("模型 {} 的文件不完整，无法设为当前", model.name));
        }
        if !model.launchable {
            return Err("该模型缺少运行配置（profile），请先在对应引擎中安装或导入该模型".into());
        }
        let mut cfg = self.config();
        cfg.model_id = model.id.clone();
        cfg.model_name = model.name.clone();
        cfg.model_path = model.path.clone();
        cfg.model_profile = model.profile.clone().unwrap_or_default();
        let running = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if running {
            self.logs.log("WARN", "app", "CONFIG_RESTART_REQUIRED", "切换模型后需要重启服务生效");
        }
        self.persist_config(&cfg)?;
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        self.logs.log(
            "INFO",
            "app",
            "MODEL_SELECTED",
            format!("id={} name={}", model.id, model.name),
        );
        Ok(self.snapshot())
    }

    pub fn stats(&self, range: &str) -> Result<StatsTotals, String> {
        let range = match range {
            "today" | "24h" | "7d" | "30d" => range,
            _ => "today",
        };
        self.telemetry.stats(range).map_err(|e| format!("无法读取计量数据：{e}"))
    }

    pub fn recent_logs(&self, limit: usize) -> Vec<LogRow> {
        self.logs.recent(limit)
    }

    pub fn recent_requests(&self, limit: usize) -> Vec<RequestRow> {
        self.telemetry.recent_requests(limit).unwrap_or_default()
    }

    pub fn log(&self, level: &str, component: &str, event: &str, message: impl Into<String>) {
        self.logs.log(level, component, event, message);
    }
}
