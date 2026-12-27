use crate::config::AppConfig;
use crate::downloads::{DownloadManager, DownloadState};
use crate::engines::{self, EngineKind, EngineProvider};
use crate::gateway::{router as gateway_router, AuthSettings, GatewayState};
use crate::gpu::{GpuArbiter, GpuOwner, GpuView, LeaseResult};
use crate::media::{LlmStatus, MediaHost, MediaService, MediaSettings, MediaStore};
use crate::lan::{apply_lan_firewall_fix, diagnose_lan_firewall, LanFirewall};

fn firewall_ack_matches(ack_port: u16, ack_exe: &str, port: u16, exe: &str) -> bool {
    if ack_port == 0 || ack_port != port {
        return false;
    }
    let norm = |p: &str| p.trim().replace('/', "\\").to_ascii_lowercase();
    !ack_exe.trim().is_empty() && norm(ack_exe) == norm(exe)
}

#[cfg(test)]
mod firewall_ack_tests {
    use super::firewall_ack_matches;

    #[test]
    fn ack_matches_same_port_and_exe_only() {
        let exe = r"C:\Users\me\AppData\Local\FineStar\finestar-desktop.exe";
        assert!(firewall_ack_matches(18401, exe, 18401, exe));
        assert!(firewall_ack_matches(18401, &exe.replace('\\', "/").to_uppercase(), 18401, exe));
        assert!(!firewall_ack_matches(0, exe, 18401, exe));
        assert!(!firewall_ack_matches(18401, exe, 18402, exe));
        assert!(!firewall_ack_matches(18401, exe, 18401, r"C:\Other\finestar-desktop.exe"));
        assert!(!firewall_ack_matches(18401, "", 18401, exe));
    }
}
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
use std::collections::HashSet;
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
    pub media_db_path: PathBuf,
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
            media_db_path: root.join("media.sqlite"),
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

#[derive(Debug, Clone, Serialize)]
pub struct StorageModel {
    pub id: String,
    pub name: String,
    pub format: String,
    pub quant: Option<String>,
    pub size_bytes: u64,
    pub path: String,
    pub last_used: Option<i64>,
    pub current: bool,
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct StorageInfo {
    pub models_dir: Option<String>,
    pub data_dir: String,
    pub logs_dir: String,
    pub models_bytes: u64,
    pub logs_bytes: u64,
    pub data_bytes: u64,
    pub disk_free_bytes: Option<u64>,
    pub disk_total_bytes: Option<u64>,
    pub models: Vec<StorageModel>,
    pub cleanable_files: usize,
    pub cleanable_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct StorageCleanResult {
    pub removed_files: usize,
    pub freed_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeBackup {
    pub version: String,
    pub target_path: String,
    pub saved_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct RuntimeInfo {
    pub available: bool,
    pub version: Option<String>,
    pub detail: Option<String>,
    pub previous_version: Option<String>,
    pub previous_saved_at: Option<i64>,
    pub can_rollback: bool,
}

fn dir_size_any(path: &Path) -> u64 {
    let mut total = 0;
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            total += dir_size_any(&entry.path());
        } else if ft.is_file() {
            total += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    total
}

fn disk_space(path: &Path) -> (Option<u64>, Option<u64>) {
    #[cfg(unix)]
    {
        let out = std::process::Command::new("df")
            .args(["-Pk", &path.to_string_lossy()])
            .output();
        if let Ok(out) = out {
            if out.status.success() {
                let text = String::from_utf8_lossy(&out.stdout);
                if let Some(line) = text.lines().last() {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if cols.len() >= 4 {
                        let total = cols[1].parse::<u64>().ok().map(|k| k.saturating_mul(1024));
                        let avail = cols[3].parse::<u64>().ok().map(|k| k.saturating_mul(1024));
                        if total.is_some() {
                            return (avail, total);
                        }
                    }
                }
            }
        }
    }
    let _ = path;
    (None, None)
}

fn walk_files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > 8 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        match entry.file_type() {
            Ok(ft) if ft.is_dir() => walk_files(&p, depth + 1, out),
            Ok(ft) if ft.is_file() => out.push(p),
            _ => {}
        }
    }
}

fn open_folder(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut cmd = std::process::Command::new("open");
    #[cfg(windows)]
    let mut cmd = std::process::Command::new("explorer");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut cmd = std::process::Command::new("xdg-open");
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        return Err("当前系统不支持打开目录".into());
    }
    #[cfg(any(unix, windows))]
    {
        cmd.arg(path);
        crate::process::std_no_window(&mut cmd);
        cmd.spawn()
            .map(|_| ())
            .map_err(|e| format!("无法打开目录：{e}"))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteHostView {
    pub id: String,
    pub name: String,
    pub root_url: String,
    pub has_key: bool,
    pub active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RemoteView {
    pub enabled: bool,
    pub state: String,
    /// Active transport when `state == "on"`: always "direct" (listener on the 100.x address).
    pub mode: Option<String>,
    pub detail: Option<String>,
    /// Legacy field kept for API compatibility; direct mode does not set it.
    pub fallback_reason: Option<String>,
}

impl RemoteView {
    fn idle(enabled: bool) -> Self {
        if enabled {
            RemoteView {
                enabled: true,
                state: "paused".into(),
                mode: None,
                detail: Some("随服务启动恢复入口".into()),
                fallback_reason: None,
            }
        } else {
            RemoteView {
                enabled: false,
                state: "off".into(),
                mode: None,
                detail: None,
                fallback_reason: None,
            }
        }
    }

    fn unavailable(enabled: bool, detail: impl Into<String>, fallback_reason: Option<String>) -> Self {
        RemoteView {
            enabled,
            state: "unavailable".into(),
            mode: None,
            detail: Some(detail.into()),
            fallback_reason,
        }
    }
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
    pub lan_base_url: Option<String>,
    pub lan_base_url_v6: Option<String>,
    pub remote_base_url: Option<String>,
    pub remote: RemoteView,
    /// Windows firewall diagnosis for LAN inbound access; never auto-modified.
    pub lan_firewall: Option<LanFirewall>,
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
    pub start_message: Option<String>,
    pub gpu: GpuView,
}

#[derive(Default)]
struct LanDiagCache {
    value: Option<LanFirewall>,
    checked_at: Option<Instant>,
    probing: bool,
}

struct RunningService {
    child: Option<Child>,
    gateway_shutdown: Option<oneshot::Sender<()>>,
    gateway_v6_shutdown: Option<oneshot::Sender<()>>,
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
    resources: Arc<Mutex<ResourcesView>>,
    telemetry: TelemetryStore,
    telemetry_tx: TelemetryHandle,
    logs: LogHub,
    secrets: Mutex<Secrets>,
    secret_file: SecretFile,
    http: reqwest::Client,
    running: Mutex<Option<RunningService>>,
    remote: Arc<RwLock<RemoteView>>,
    remote_url: Arc<RwLock<Option<String>>>,
    lan_diag: Arc<Mutex<LanDiagCache>>,
    last_error: Mutex<Option<String>>,
    start_begin: Mutex<Option<Instant>>,
    start_message: Mutex<Option<String>>,
    model_loading: Arc<AtomicBool>,
    op_lock: AsyncMutex<()>,
    fix_lock: AsyncMutex<()>,
    downloads: DownloadManager,
    gpu: Arc<GpuArbiter>,
    media: Arc<MediaService>,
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

/// Bind one gateway listener on all interfaces for the given IP family.
fn bind_gateway_listener(ipv6: bool, port: u16) -> std::io::Result<tokio::net::TcpListener> {
    use socket2::{Domain, Protocol, Socket, Type};
    use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
    let socket = if ipv6 {
        let s = Socket::new(Domain::IPV6, Type::STREAM, Some(Protocol::TCP))?;
        s.set_only_v6(true)?;
        #[cfg(unix)]
        s.set_reuse_address(true)?;
        s.bind(&SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)).into())?;
        s
    } else {
        let s = Socket::new(Domain::IPV4, Type::STREAM, Some(Protocol::TCP))?;
        #[cfg(unix)]
        s.set_reuse_address(true)?;
        s.bind(&SocketAddr::from((Ipv4Addr::UNSPECIFIED, port)).into())?;
        s
    };
    socket.listen(1024)?;
    socket.set_nonblocking(true)?;
    let listener: std::net::TcpListener = socket.into();
    tokio::net::TcpListener::from_std(listener)
}

/// Round a sample to one decimal so memory shows as e.g. `10.5` instead of `10.5244…`.
fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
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
        let remote = RemoteView::idle(cfg.remote_enabled);
        let gpu = Arc::new(GpuArbiter::new(&paths.data_dir));
        gpu.refresh_gpus();
        let media_store = Arc::new(MediaStore::open(&paths.media_db_path)?);
        let media = MediaService::new(media_store, gpu.clone());
        let runtime = Self {
            paths: paths.clone(),
            config: RwLock::new(cfg),
            machine: Mutex::new(ServiceMachine::new()),
            auth,
            live: Arc::new(LiveMetrics::default()),
            resources: Arc::new(Mutex::new(ResourcesView::default())),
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
            lan_diag: Arc::new(Mutex::new(LanDiagCache::default())),
            last_error: Mutex::new(None),
            start_begin: Mutex::new(None),
            start_message: Mutex::new(None),
            model_loading: Arc::new(AtomicBool::new(false)),
            op_lock: AsyncMutex::new(()),
            fix_lock: AsyncMutex::new(()),
            downloads,
            gpu,
            media,
            host_name: host_name(),
            platform: platform_name(),
        };
        if !paths.config_path.exists() {
            let _ = runtime.persist_config(&runtime.config.read().unwrap().clone());
        }
        let boot_cfg = runtime.config();
        crate::telemetry::set_retention_days(boot_cfg.log_retention_days);
        runtime.downloads.configure(
            &boot_cfg.download_proxy,
            boot_cfg.download_concurrency,
            boot_cfg.download_segments,
        );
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

    pub fn data_dir(&self) -> PathBuf {
        self.paths.data_dir.clone()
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
            .with_upstream_loading(self.model_loading.clone())
            .with_media(self.media.clone())
    }

    pub fn snapshot(&self) -> Snapshot {
        let cfg = self.config();
        let secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let state = self.machine.lock().unwrap_or_else(|e| e.into_inner()).state();
        let running_guard = self.running.lock().unwrap_or_else(|e| e.into_inner());
        let uptime_seconds = running_guard.as_ref().map(|r| r.started_at.elapsed().as_secs());
        let is_up = running_guard.is_some() && matches!(state, ServiceState::Available | ServiceState::LoadingModel);
        let live = if is_up { Some(self.live.snapshot()) } else { None };
        let resources = if is_up {
            Some(self.resources.lock().unwrap_or_else(|e| e.into_inner()).clone())
        } else {
            None
        };
        let remote = self.remote.read().unwrap_or_else(|e| e.into_inner()).clone();
        let public_enabled = cfg.public_enabled && remote.enabled;
        let remote_base_url = if remote.state == "on" {
            self.remote_url.read().unwrap_or_else(|e| e.into_inner()).clone()
        } else {
            None
        };
        self.spawn_lan_diag_if_stale();
        let lan_firewall = self
            .lan_diag
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .value
            .clone();
        let start_elapsed_secs = if matches!(state, ServiceState::Preparing | ServiceState::Starting | ServiceState::LoadingModel) {
            self.start_begin.lock().unwrap_or_else(|e| e.into_inner()).map(|t| t.elapsed().as_secs())
        } else {
            None
        };
        let start_message = if matches!(state, ServiceState::Preparing | ServiceState::Starting | ServiceState::LoadingModel) {
            self.start_message.lock().unwrap_or_else(|e| e.into_inner()).clone()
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
            lan_base_url: cfg.lan_base_url(),
            lan_base_url_v6: cfg.lan_base_url_v6(),
            remote_base_url,
            remote,
            lan_firewall,
            api_key_required: cfg.api_key_required && secrets.api_key.is_some(),
            api_key_preview: secrets.api_key.as_deref().map(mask_key),
            autostart_app: cfg.autostart_app,
            autostart_service: cfg.autostart_service,
            public_enabled,
            live,
            resources,
            recent_requests: self.telemetry.recent_requests(12).unwrap_or_default(),
            logs: self.logs.recent(50),
            error: self.last_error.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            start_elapsed_secs,
            start_message,
            gpu: self.media.gpu_view(),
        }
    }

    fn fail_start(&self, message: String) -> Result<Snapshot, String> {
        self.gpu.release_owner(GpuOwner::Llm);
        self.model_loading.store(false, Ordering::Relaxed);
        *self.start_begin.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.start_message.lock().unwrap_or_else(|e| e.into_inner()) = None;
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
        *r = RemoteView::idle(enabled);
    }

    /// Kick off a background Windows firewall probe when the cached LAN
    /// diagnosis is missing or older than 30 seconds. The probe only reports
    /// state; it never modifies firewall rules.
    fn spawn_lan_diag_if_stale(&self) {
        let Some(lan_ip) = crate::config::lan_ipv4() else {
            return;
        };
        let port = self.config().local_port;
        let Ok(handle) = tokio::runtime::Handle::try_current() else {
            return;
        };
        {
            let mut c = self.lan_diag.lock().unwrap_or_else(|e| e.into_inner());
            let fresh = c
                .checked_at
                .is_some_and(|t| t.elapsed() < Duration::from_secs(30));
            if c.probing || fresh {
                return;
            }
            c.probing = true;
        }
        let exe = std::env::current_exe().ok();
        let cache = self.lan_diag.clone();
        let logs = self.logs.clone();
        handle.spawn(async move {
            let fw = diagnose_lan_firewall(exe, port, Some(lan_ip)).await;
            let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
            let was_bad = c
                .value
                .as_ref()
                .is_some_and(|v| v.firewall && (v.blocked || !v.allowed));
            let bad_detail = fw
                .as_ref()
                .filter(|v| v.firewall && (v.blocked || !v.allowed))
                .map(|v| {
                    format!(
                        "profile={} blocked={} allowed={} port={}",
                        v.profile.as_deref().unwrap_or("-"),
                        v.blocked,
                        v.allowed,
                        port
                    )
                });
            let now_bad = bad_detail.is_some();
            c.value = fw;
            c.checked_at = Some(Instant::now());
            c.probing = false;
            drop(c);
            if let (true, false, Some(detail)) = (now_bad, was_bad, bad_detail) {
                logs.log(
                    "WARN",
                    "app",
                    "LAN_FIREWALL_BLOCKED",
                    format!("{detail}；防火墙未放行入站，详见「连接」页"),
                );
            }
        });
    }

    /// Publish the remote entry as a direct tailnet listener on the 100.x
    /// address. Tailscale Serve is not used, so no admin-console setup is needed.
    async fn publish_remote(
        &self,
        cfg: &AppConfig,
        status: &TailscaleStatus,
    ) -> (Option<oneshot::Sender<()>>, RemoteView, Option<String>) {
        // Bind only the Tailscale IPv4 (never 0.0.0.0).
        let Some(ip) = status
            .ipv4
            .as_deref()
            .and_then(|s| s.parse::<std::net::Ipv4Addr>().ok())
        else {
            let detail = "Tailscale 未分配私网 IPv4 地址".to_string();
            self.logs.log("ERROR", "tailscale", "TS_DIRECT_FAILED", detail.clone());
            return (None, RemoteView::unavailable(true, detail, None), None);
        };
        let addr = std::net::SocketAddr::new(std::net::IpAddr::V4(ip), cfg.remote_ingress_port);
        match tokio::net::TcpListener::bind(addr).await {
            Ok(listener) => {
                let remote_gw = self.gateway_state("tailnet", cfg);
                let (tx, rx) = oneshot::channel::<()>();
                tokio::spawn(async move {
                    let _ = axum::serve(listener, gateway_router(remote_gw))
                        .with_graceful_shutdown(async move {
                            let _ = rx.await;
                        })
                        .await;
                });
                let url = format!("http://{}:{}/v1", ip, cfg.remote_ingress_port);
                self.logs.log(
                    "INFO",
                    "tailscale",
                    "TS_DIRECT_ON",
                    format!("addr={} url={}", addr, url),
                );
                let detail = format!("直连 · {}:{}", ip, cfg.remote_ingress_port);
                let mut view = RemoteView {
                    enabled: true,
                    state: "on".into(),
                    mode: Some("direct".into()),
                    detail: Some(detail),
                    fallback_reason: None,
                };
                let mut url = Some(url);
                if cfg.public_enabled {
                    match status.dns_name.as_deref() {
                        Some(dns) => {
                            let ts = TailscaleProvider::new(cfg.tailscale_bin.clone());
                            match ts.funnel_on(cfg.serve_port, &ip.to_string(), cfg.remote_ingress_port).await {
                                Ok(()) => {
                                    let public_url = format!("https://{}:{}/v1", dns, cfg.serve_port);
                                    view.mode = Some("public".into());
                                    view.detail = Some(format!("公网 · Tailscale Funnel (HTTPS {})", cfg.serve_port));
                                    self.logs.log("INFO", "tailscale", "TS_FUNNEL_ON", format!("url={public_url}"));
                                    url = Some(public_url);
                                }
                                Err(e) => {
                                    self.logs.log("WARN", "tailscale", "TS_FUNNEL_FAILED", e.clone());
                                    view.fallback_reason = Some(e);
                                    let mut next = self.config();
                                    if next.public_enabled {
                                        next.public_enabled = false;
                                        if let Err(pe) = self.persist_config(&next) {
                                            self.logs.log("WARN", "app", "CONFIG_SAVE_FAILED", pe);
                                        }
                                        *self.config.write().unwrap_or_else(|e| e.into_inner()) = next;
                                    }
                                }
                            }
                        }
                        None => {
                            view.fallback_reason = Some("Tailscale 未返回 MagicDNS 名称".into());
                        }
                    }
                }
                (Some(tx), view, url)
            }
            Err(e) => {
                let detail = format!("无法监听 Tailscale 直连地址 {addr}：{e}");
                self.logs.log("ERROR", "tailscale", "TS_DIRECT_BIND_FAILED", detail.clone());
                (None, RemoteView::unavailable(true, detail, None), None)
            }
        }
    }

    pub async fn start_service(&self) -> Result<Snapshot, String> {
        let _guard = self.op_lock.lock().await;
        let already_running = {
            let st = self.machine.lock().unwrap_or_else(|e| e.into_inner()).state();
            let has_running = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
            has_running && matches!(st, ServiceState::Available | ServiceState::LoadingModel | ServiceState::Preparing | ServiceState::Stopping)
        };
        if already_running {
            return Ok(self.snapshot());
        }
        let device = self.config().llm_gpu_device.unwrap_or(0);
        if let LeaseResult::Busy { holder } = self.gpu.request(GpuOwner::Llm, device, "LLM 服务") {
            let msg = format!("显卡 GPU {device} 正被{}占用", holder.label);
            *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
            self.logs.log("WARN", "gpu", "GPU_LEASE_DENIED", format!("owner=llm device={device} holder={}", holder.label));
            return Err(msg);
        }
        let mut cfg = self.config();
        if cfg.model_path.trim().is_empty() {
            let msg = "尚未选择模型文件，请先在设置中配置模型路径".to_string();
            *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
            self.logs.log("WARN", "app", "SERVICE_NO_MODEL", msg.clone());
            return Err(msg);
        }
        if cfg.model_profile.trim().is_empty() {
            let model_file = Path::new(cfg.model_path.trim());
            if !model_file.is_file() {
                let msg = format!("模型文件不存在：{}", cfg.model_path.trim());
                *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
                self.logs.log("WARN", "app", "SERVICE_MODEL_MISSING", msg.clone());
                return Err(msg);
            }
            if !crate::models::gguf_files_complete(model_file) {
                let msg = "模型文件不完整（分片下载未完成），请到「模型」页继续下载后再启动".to_string();
                *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
                self.logs.log("WARN", "app", "SERVICE_MODEL_INCOMPLETE", msg.clone());
                return Err(msg);
            }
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
        if kind == EngineKind::Strata
            && !cfg.model_profile.trim().is_empty()
            && !Path::new(cfg.model_profile.trim()).is_file()
        {
            if let Some(resolved) = crate::models::resolve_strata_profile(&cfg.model_profile) {
                let resolved_text = resolved.to_string_lossy().to_string();
                self.logs.log(
                    "WARN",
                    "strata",
                    "PROFILE_FALLBACK",
                    format!("{} -> {}", cfg.model_profile.trim(), resolved_text),
                );
                cfg.model_profile = resolved_text;
                let _ = self.update_config(cfg.clone());
            }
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
        *self.start_message.lock().unwrap_or_else(|e| e.into_inner()) = None;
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
        if kind == EngineKind::Strata && cfg.tune_before_start {
            self.maybe_pretune(&cfg, &run_id).await;
        }
        self.model_loading.store(true, Ordering::Relaxed);

        let mut last_err: Option<std::io::Error> = None;
        let mut bound = None;
        for attempt in 0..10 {
            match bind_gateway_listener(false, cfg.local_port) {
                Ok(l) => {
                    bound = Some(l);
                    break;
                }
                Err(e) => {
                    last_err = Some(e);
                    if attempt < 9 {
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
        let local_listener = match bound {
            Some(l) => l,
            None => {
                let msg = format!(
                    "无法监听本机端口 {}：{}",
                    cfg.local_port,
                    last_err.map(|e| e.to_string()).unwrap_or_default()
                );
                return self.fail_start(msg);
            }
        };
        let local_v6_listener = bind_gateway_listener(true, cfg.local_port).ok();
        let local_gw = self.gateway_state("local", &cfg);
        let (gateway_shutdown, gateway_rx) = oneshot::channel::<()>();
        let gw4 = local_gw.clone();
        tokio::spawn(async move {
            let _ = axum::serve(local_listener, gateway_router(gw4))
                .with_graceful_shutdown(async move {
                    let _ = gateway_rx.await;
                })
                .await;
        });
        let mut gateway_v6_shutdown: Option<oneshot::Sender<()>> = None;
        if let Some(v6_listener) = local_v6_listener {
            let (tx, rx) = oneshot::channel::<()>();
            let gw6 = local_gw;
            tokio::spawn(async move {
                let _ = axum::serve(v6_listener, gateway_router(gw6))
                    .with_graceful_shutdown(async move {
                        let _ = rx.await;
                    })
                    .await;
            });
            gateway_v6_shutdown = Some(tx);
        }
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
                if let Some(tx) = gateway_v6_shutdown.take() {
                    let _ = tx.send(());
                }
                return self.fail_start(e);
            }
        };

        let deadline = Instant::now() + Duration::from_secs(cfg.startup_timeout_secs.max(1));
        let mut ready = false;
        loop {
            if let Ok(Some(status)) = child.try_wait() {
                let _ = gateway_shutdown.send(());
                if let Some(tx) = gateway_v6_shutdown.take() {
                    let _ = tx.send(());
                }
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
            if let Some(tx) = gateway_v6_shutdown.take() {
                let _ = tx.send(());
            }
            crate::process::kill_process_tree(&mut child).await;
            let msg = format!("{} 在 {} 秒内未就绪", kind.label(), cfg.startup_timeout_secs);
            self.logs.log("ERROR", kind.as_str(), "ENGINE_START_TIMEOUT", msg.clone());
            return self.fail_start(msg);
        }
        self.model_loading.store(false, Ordering::Relaxed);
        *self.start_begin.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.start_message.lock().unwrap_or_else(|e| e.into_inner()) = None;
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
            // Tailscale is optional: never let a missing/unready Tailscale block or
            // delay local service startup. Only try the remote entry when it is ready.
            let ts = TailscaleProvider::new(cfg.tailscale_bin.clone());
            let ts_status = tokio::time::timeout(Duration::from_secs(2), ts.status())
                .await
                .unwrap_or_default();
            if !ts_status.ready() {
                let msg = ts_status
                    .detail
                    .unwrap_or_else(|| "Tailscale 未安装或未登录，远程入口未开启".into());
                self.logs.log("WARN", "tailscale", "TS_UNAVAILABLE", msg.clone());
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) =
                    RemoteView::unavailable(true, msg, None);
            } else {
                let (shutdown, view, url) = self.publish_remote(&cfg, &ts_status).await;
                remote_shutdown = shutdown;
                remote_url = url;
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = view;
            }
        } else {
            *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView::idle(false);
        }
        *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = remote_url;

        let (health_shutdown, mut health_rx) = oneshot::channel::<()>();
        let telemetry = self.telemetry.clone();
        let http = self.http.clone();
        let upstream = cfg.upstream_url.clone();
        let remote_view = self.remote.clone();
        let live_metrics = self.live.clone();
        let resource_state = self.resources.clone();
        let slots_key = internal_key.clone();
        *resource_state.lock().unwrap_or_else(|e| e.into_inner()) = ResourcesView::default();
        let upstream_healthy = Arc::new(AtomicBool::new(true));
        let healthy_flag = upstream_healthy.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(5));
            let mut slots_interval = tokio::time::interval(Duration::from_secs(1));
            slots_interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            let mut slot_misses = 0u32;
            loop {
                tokio::select! {
                    _ = &mut health_rx => break,
                    _ = slots_interval.tick() => {
                        match strata::fetch_slots(&http, &upstream, slots_key.as_deref()).await {
                            Some((used, max)) => {
                                slot_misses = 0;
                                live_metrics.set_slots(Some(used), Some(max));
                            }
                            None => {
                                slot_misses = slot_misses.saturating_add(1);
                                if slot_misses >= 3 {
                                    live_metrics.set_slots(None, None);
                                }
                            }
                        }
                    }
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
                        // 5 s hardware / context sample for the overview sensors.
                        let gpu = crate::resources::fetch_gpu_sample().await;
                        let (context_tokens, context_max) =
                            crate::resources::fetch_engine_context(&http, &upstream, slots_key.as_deref()).await;
                        let view = ResourcesView {
                            gpu_pct: gpu.as_ref().map(|g| round1(g.utilization_pct)),
                            memory_used_gb: gpu.as_ref().map(|g| round1(g.memory_used_mb / 1024.0)),
                            memory_total_gb: gpu.as_ref().map(|g| round1(g.memory_total_mb / 1024.0)),
                            context_tokens,
                            context_max,
                        };
                        *resource_state.lock().unwrap_or_else(|e| e.into_inner()) = view;
                    }
                }
            }
        });

        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(RunningService {
            child: Some(child),
            gateway_shutdown: Some(gateway_shutdown),
            gateway_v6_shutdown,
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
        self.model_loading.store(false, Ordering::Relaxed);
        *self.start_message.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let cfg = self.config();
        let running = self.running.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(running) = running else {
            self.gpu.release_owner(GpuOwner::Llm);
            {
                let mut m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
                if matches!(m.state(), ServiceState::Unavailable) {
                    let _ = m.apply(ServiceEvent::StopRequested);
                    let _ = m.apply(ServiceEvent::Stopped);
                }
            }
            return Ok(self.snapshot());
        };
        {
            let mut m = self.machine.lock().unwrap_or_else(|e| e.into_inner());
            let _ = m.apply(ServiceEvent::StopRequested);
        }
        self.logs.log("INFO", "app", "SERVICE_STOPPING", format!("run={}", running.run_id));
        let remote_view = self.remote.read().unwrap_or_else(|e| e.into_inner()).clone();
        if remote_view.state == "on" {
            let ts = TailscaleProvider::new(cfg.tailscale_bin.clone());
            match remote_view.mode.as_deref() {
                Some("public") => {
                    if let Err(e) = ts.funnel_off(cfg.serve_port).await {
                        self.logs.log("WARN", "tailscale", "TS_FUNNEL_OFF_FAILED", e);
                    }
                }
                Some("direct") | None => {}
                _ => {
                    if let Err(e) = ts.serve_off(cfg.serve_port).await {
                        self.logs.log("WARN", "tailscale", "TS_SERVE_OFF_FAILED", e);
                    }
                }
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
        if let Some(tx) = running.gateway_v6_shutdown {
            let _ = tx.send(());
        }
        if let Some(mut child) = running.child {
            crate::process::kill_process_tree(&mut child).await;
        }
        running.upstream_healthy.store(false, Ordering::Relaxed);
        self.gpu.release_owner(GpuOwner::Llm);
        self.live.reset();
        *self.resources.lock().unwrap_or_else(|e| e.into_inner()) = ResourcesView::default();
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
            let already_on = {
                let r = self.remote.read().unwrap_or_else(|e| e.into_inner());
                r.enabled && r.state == "on"
            };
            if already_on {
                return Ok(self.snapshot());
            }
            let status = ts.status().await;
            if !status.ready() {
                let msg = status.detail.unwrap_or_else(|| "Tailscale 未运行或未登录".into());
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) =
                    RemoteView::unavailable(false, msg.clone(), None);
                *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(msg.clone());
                self.logs.log("WARN", "tailscale", "TS_UNAVAILABLE", msg.clone());
                return Err(msg);
            }
            let is_running = {
                let st = self.machine.lock().unwrap_or_else(|e| e.into_inner()).state();
                st == ServiceState::Available && self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some()
            };
            if is_running {
                let (shutdown, view, url) = self.publish_remote(&cfg, &status).await;
                if view.state != "on" {
                    let e = view
                        .detail
                        .clone()
                        .unwrap_or_else(|| "远程入口开启失败".into());
                    *self.remote.write().unwrap_or_else(|e| e.into_inner()) =
                        RemoteView::unavailable(false, e.clone(), view.fallback_reason);
                    *self.last_error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.clone());
                    return Err(e);
                }
                if let Some(running) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                    if let Some(tx) = shutdown {
                        if let Some(old) = running.remote_shutdown.replace(tx) {
                            let _ = old.send(());
                        }
                    }
                }
                *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = url;
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = view;
            } else {
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                    enabled: true,
                    state: "paused".into(),
                    mode: None,
                    detail: Some("随服务启动恢复入口".into()),
                    fallback_reason: None,
                };
            }
            cfg.remote_enabled = true;
            self.persist_config(&cfg)?;
            *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        } else {
            let remote_view = self.remote.read().unwrap_or_else(|e| e.into_inner()).clone();
            if remote_view.state == "on" {
                match remote_view.mode.as_deref() {
                    Some("public") => {
                        if let Err(e) = ts.funnel_off(cfg.serve_port).await {
                            self.logs.log("WARN", "tailscale", "TS_FUNNEL_OFF_FAILED", e);
                        }
                    }
                    Some("direct") | None => {}
                    _ => {
                        if let Err(e) = ts.serve_off(cfg.serve_port).await {
                            self.logs.log("WARN", "tailscale", "TS_SERVE_OFF_FAILED", e);
                        }
                    }
                }
            }
            if let Some(running) = self.running.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
                if let Some(tx) = running.remote_shutdown.take() {
                    let _ = tx.send(());
                }
            }
            *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = None;
            *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView::idle(false);
            cfg.remote_enabled = false;
            cfg.public_enabled = false;
            self.persist_config(&cfg)?;
            self.logs.log("INFO", "tailscale", "TS_REMOTE_OFF", "remote access disabled");
            *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        }
        Ok(self.snapshot())
    }

    pub async fn set_public_enabled(&self, enabled: bool, enable_api_key: bool) -> Result<Snapshot, String> {
        let _guard = self.op_lock.lock().await;
        if enabled {
            let cfg = self.config();
            if !cfg.remote_enabled {
                return Err("请先开启仅 tailnet 的远程访问".into());
            }
            if enable_api_key && !cfg.api_key_required {
                self.set_api_key(true)?;
            }
            let cfg = self.config();
            let running = {
                let r = self.remote.read().unwrap_or_else(|e| e.into_inner());
                r.enabled && r.state == "on"
            };
            if running {
                let ts = TailscaleProvider::new(cfg.tailscale_bin.clone());
                let status = ts.status().await;
                if !status.ready() {
                    return Err(status.detail.unwrap_or_else(|| "Tailscale 未运行或未登录".into()));
                }
                let Some(ip) = status.ipv4.clone() else {
                    return Err("Tailscale 未分配私网 IPv4 地址".into());
                };
                let Some(dns) = status.dns_name.clone() else {
                    return Err("Tailscale 未返回 MagicDNS 名称".into());
                };
                if let Err(e) = ts.funnel_on(cfg.serve_port, &ip, cfg.remote_ingress_port).await {
                    self.logs.log("WARN", "tailscale", "TS_FUNNEL_FAILED", e.clone());
                    return Err(e);
                }
                let mut next = cfg.clone();
                next.public_enabled = true;
                self.persist_config(&next)?;
                let serve_port = next.serve_port;
                *self.config.write().unwrap_or_else(|e| e.into_inner()) = next;
                let public_url = format!("https://{}:{}/v1", dns, serve_port);
                *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = Some(public_url.clone());
                *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                    enabled: true,
                    state: "on".into(),
                    mode: Some("public".into()),
                    detail: Some(format!("公网 · Tailscale Funnel (HTTPS {})", serve_port)),
                    fallback_reason: None,
                };
                self.logs.log("INFO", "tailscale", "TS_FUNNEL_ON", format!("url={public_url}"));
            } else {
                let mut next = cfg.clone();
                next.public_enabled = true;
                self.persist_config(&next)?;
                *self.config.write().unwrap_or_else(|e| e.into_inner()) = next;
            }
        } else {
            let mut cfg = self.config();
            let mode = self.remote.read().unwrap_or_else(|e| e.into_inner()).mode.clone();
            let ts = TailscaleProvider::new(cfg.tailscale_bin.clone());
            if mode.as_deref() == Some("public") {
                if let Err(e) = ts.funnel_off(cfg.serve_port).await {
                    self.logs.log("WARN", "tailscale", "TS_FUNNEL_OFF_FAILED", e);
                }
                let status = ts.status().await;
                match status.ipv4.clone() {
                    Some(ip) if status.ready() => {
                        let direct = format!("http://{}:{}/v1", ip, cfg.remote_ingress_port);
                        *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = Some(direct);
                        *self.remote.write().unwrap_or_else(|e| e.into_inner()) = RemoteView {
                            enabled: true,
                            state: "on".into(),
                            mode: Some("direct".into()),
                            detail: Some(format!("直连 · {}:{}", ip, cfg.remote_ingress_port)),
                            fallback_reason: None,
                        };
                    }
                    _ => {
                        *self.remote_url.write().unwrap_or_else(|e| e.into_inner()) = None;
                        self.reset_remote_idle(true);
                    }
                }
            }
            cfg.public_enabled = false;
            self.persist_config(&cfg)?;
            *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
            self.logs.log("INFO", "tailscale", "TS_FUNNEL_OFF", "public access disabled");
        }
        Ok(self.snapshot())
    }

    pub fn list_remote_hosts(&self) -> Vec<RemoteHostView> {
        let cfg = self.config();
        let secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).clone();
        cfg.remote_hosts
            .iter()
            .map(|h| RemoteHostView {
                id: h.id.clone(),
                name: h.name.clone(),
                root_url: h.root_url.clone(),
                has_key: secrets.remote_keys.get(&h.id).is_some_and(|k| !k.is_empty()),
                active: cfg.active_remote_id == h.id,
            })
            .collect()
    }

    pub fn save_remote_host(
        &self,
        id: Option<&str>,
        name: &str,
        root_url: &str,
        api_key: Option<&str>,
        clear_key: bool,
    ) -> Result<Vec<RemoteHostView>, String> {
        let root = root_url.trim().trim_end_matches('/').to_string();
        let some_host = root
            .strip_prefix("https://")
            .or_else(|| root.strip_prefix("http://"))
            .unwrap_or("");
        if some_host.is_empty() || some_host.contains(char::is_whitespace) {
            return Err("地址格式错误：请填写 http:// 或 https:// 开头的根地址".into());
        }
        let mut cfg = self.config();
        let mut secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let target_id = match id.map(str::trim).filter(|s| !s.is_empty()) {
            Some(existing) => {
                if !cfg.remote_hosts.iter().any(|h| h.id == existing) {
                    return Err("远程主机不存在".into());
                }
                existing.to_string()
            }
            None => {
                let mut new_id = String::new();
                while new_id.is_empty()
                    || cfg.remote_hosts.iter().any(|h| h.id == new_id)
                    || secrets.remote_keys.contains_key(&new_id)
                {
                    new_id = new_run_id();
                }
                new_id
            }
        };
        let display_name = if name.trim().is_empty() {
            root.clone()
        } else {
            name.trim().to_string()
        };
        let host = crate::config::RemoteHost {
            id: target_id.clone(),
            name: display_name,
            root_url: root,
        };
        if let Some(existing) = cfg.remote_hosts.iter_mut().find(|h| h.id == target_id) {
            *existing = host;
        } else {
            cfg.remote_hosts.push(host);
        }
        if clear_key {
            secrets.remote_keys.remove(&target_id);
        }
        if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
            secrets.remote_keys.insert(target_id.clone(), key.to_string());
        }
        self.secret_file.save(&secrets)?;
        *self.secrets.lock().unwrap_or_else(|e| e.into_inner()) = secrets;
        let cfg = cfg.sanitize();
        self.persist_config(&cfg)?;
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        self.logs.log("INFO", "remote", "REMOTE_HOST_SAVED", format!("id={target_id}"));
        Ok(self.list_remote_hosts())
    }

    pub fn delete_remote_host(&self, id: &str) -> Result<Vec<RemoteHostView>, String> {
        let mut cfg = self.config();
        let before = cfg.remote_hosts.len();
        cfg.remote_hosts.retain(|h| h.id != id);
        if cfg.remote_hosts.len() == before {
            return Err("远程主机不存在".into());
        }
        if cfg.active_remote_id == id {
            cfg.active_remote_id.clear();
        }
        let mut secrets = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).clone();
        secrets.remote_keys.remove(id);
        self.secret_file.save(&secrets)?;
        *self.secrets.lock().unwrap_or_else(|e| e.into_inner()) = secrets;
        self.persist_config(&cfg)?;
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        self.logs.log("INFO", "remote", "REMOTE_HOST_REMOVED", format!("id={id}"));
        Ok(self.list_remote_hosts())
    }

    pub fn set_active_remote(&self, id: &str) -> Result<Vec<RemoteHostView>, String> {
        let mut cfg = self.config();
        let id = id.trim();
        if !id.is_empty() && !cfg.remote_hosts.iter().any(|h| h.id == id) {
            return Err("远程主机不存在".into());
        }
        cfg.active_remote_id = id.to_string();
        self.persist_config(&cfg)?;
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = cfg;
        Ok(self.list_remote_hosts())
    }

    pub async fn test_remote_host(&self, id: &str) -> Result<serde_json::Value, String> {
        let cfg = self.config();
        let Some(host) = cfg.remote_hosts.iter().find(|h| h.id == id) else {
            return Err("远程主机不存在".into());
        };
        let root = host.root_url.trim_end_matches('/').to_string();
        let key = self.secrets.lock().unwrap_or_else(|e| e.into_inner()).remote_keys.get(id).cloned();
        let url = format!("{root}/v1/models");
        let mut req = self.http.get(&url).timeout(Duration::from_secs(6));
        if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
            req = req.bearer_auth(key);
        }
        let failed = |category: &str, status: Option<u16>, detail: String| -> serde_json::Value {
            serde_json::json!({
                "ok": false,
                "status": status,
                "category": category,
                "detail": detail,
                "models": { "ok": false, "status": status, "error": detail },
                "gen": { "ok": false, "status": null, "ttft_ms": null, "error": "skipped" }
            })
        };
        let resp = match req.send().await {
            Ok(resp) => resp,
            Err(e) => {
                let timeout = e.is_timeout();
                let detail = if timeout {
                    "连接超时：主机可能未开机或不在同一 tailnet".to_string()
                } else {
                    format!("无法连接：{e}")
                };
                return Ok(failed(if timeout { "timeout" } else { "unreachable" }, None, detail));
            }
        };
        let status = resp.status();
        if !status.is_success() {
            if status.as_u16() == 401 || status.as_u16() == 403 {
                return Ok(failed("unauthorized", Some(status.as_u16()), "主机启用了 API Key 或密钥错误".into()));
            }
            return Ok(failed("entry", Some(status.as_u16()), format!("推理入口返回 HTTP {}", status.as_u16())));
        }
        let models_text = resp.text().await.unwrap_or_default();
        let models_json: serde_json::Value = serde_json::from_str(&models_text).unwrap_or_default();
        let model = models_json
            .pointer("/data/0/id")
            .and_then(|v| v.as_str())
            .map(String::from);
        let Some(model) = model else {
            return Ok(serde_json::json!({
                "ok": true,
                "status": status.as_u16(),
                "category": "ok",
                "detail": null,
                "models": { "ok": true, "status": status.as_u16(), "error": null },
                "gen": { "ok": true, "status": null, "ttft_ms": null, "error": null }
            }));
        };
        let gen_url = format!("{root}/v1/chat/completions");
        let body = serde_json::json!({
            "model": model,
            "messages": [{ "role": "user", "content": "Reply with OK only." }],
            "max_tokens": 4,
            "stream": false
        });
        let mut gen = self
            .http
            .post(&gen_url)
            .timeout(Duration::from_secs(30))
            .header("content-type", "application/json")
            .body(body.to_string());
        if let Some(key) = key.as_deref().filter(|k| !k.is_empty()) {
            gen = gen.bearer_auth(key);
        }
        let started = std::time::Instant::now();
        match gen.send().await {
            Ok(r) => {
                let gs = r.status();
                let ok = gs.is_success();
                let detail = if ok { None } else { Some(format!("最小生成返回 HTTP {}", gs.as_u16())) };
                Ok(serde_json::json!({
                    "ok": ok,
                    "status": gs.as_u16(),
                    "category": if ok { "ok" } else { "entry" },
                    "detail": detail,
                    "models": { "ok": true, "status": status.as_u16(), "error": null },
                    "gen": { "ok": ok, "status": gs.as_u16(), "ttft_ms": if ok { Some(started.elapsed().as_millis() as u64) } else { None }, "error": if ok { None } else { detail } }
                }))
            }
            Err(e) => {
                let timeout = e.is_timeout();
                let detail = if timeout { "最小生成超时".to_string() } else { format!("最小生成失败：{e}") };
                Ok(serde_json::json!({
                    "ok": false,
                    "status": null,
                    "category": if timeout { "timeout" } else { "entry" },
                    "detail": detail,
                    "models": { "ok": true, "status": status.as_u16(), "error": null },
                    "gen": { "ok": false, "status": null, "ttft_ms": null, "error": detail }
                }))
            }
        }
    }

    pub fn clear_logs(&self) {
        self.logs.clear();
        let _ = self.telemetry.clear();
    }

    fn stale_partial_files(&self) -> Vec<PathBuf> {
        let cfg = self.config();
        let mut keep: HashSet<PathBuf> = HashSet::new();
        for job in self.downloads.jobs() {
            if job.state.is_active() || matches!(job.state, DownloadState::Paused) {
                keep.insert(PathBuf::from(format!("{}.part", job.dest_path)));
            }
        }
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(dir) = self.effective_models_dir() {
            roots.push(dir);
        }
        if !cfg.media_models_dir.trim().is_empty() {
            roots.push(PathBuf::from(cfg.media_models_dir.trim()));
        }
        let mut files = Vec::new();
        for root in roots {
            let mut all = Vec::new();
            walk_files(&root, 0, &mut all);
            for f in all {
                let is_part = f
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.ends_with(".part"))
                    .unwrap_or(false);
                if is_part && !keep.contains(&f) {
                    files.push(f);
                }
            }
        }
        files
    }

    pub fn storage_info(&self) -> StorageInfo {
        let scan = self.list_models();
        let mut models = Vec::new();
        let mut models_bytes = 0u64;
        for m in &scan.models {
            models_bytes += m.size_bytes;
            models.push(StorageModel {
                id: m.id.clone(),
                name: m.name.clone(),
                format: m.format.clone(),
                quant: m.quant.clone(),
                size_bytes: m.size_bytes,
                path: m.path.clone(),
                last_used: m.modified_at,
                current: scan.selected_id.as_deref() == Some(m.id.as_str()),
                ready: m.ready,
            });
        }
        let logs_bytes = dir_size_any(&self.paths.logs_dir);
        let data_bytes = dir_size_any(&self.paths.data_dir);
        let models_dir = self.effective_models_dir();
        let disk_base = models_dir
            .clone()
            .unwrap_or_else(|| self.paths.data_dir.clone());
        let (disk_free_bytes, disk_total_bytes) = disk_space(&disk_base);
        let partials = self.stale_partial_files();
        let cleanable_bytes = partials
            .iter()
            .map(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
            .sum();
        StorageInfo {
            models_dir: models_dir.map(|p| p.to_string_lossy().to_string()),
            data_dir: self.paths.data_dir.to_string_lossy().to_string(),
            logs_dir: self.paths.logs_dir.to_string_lossy().to_string(),
            models_bytes,
            logs_bytes,
            data_bytes,
            disk_free_bytes,
            disk_total_bytes,
            models,
            cleanable_files: partials.len(),
            cleanable_bytes,
        }
    }

    pub fn clean_storage(&self) -> Result<StorageCleanResult, String> {
        let files = self.stale_partial_files();
        let mut removed_files = 0;
        let mut freed_bytes = 0;
        for f in files {
            let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
            if std::fs::remove_file(&f).is_ok() {
                removed_files += 1;
                freed_bytes += size;
            }
        }
        self.logs.log(
            "INFO",
            "storage",
            "STORAGE_CLEANED",
            format!("files={removed_files} freed={freed_bytes}"),
        );
        Ok(StorageCleanResult {
            removed_files,
            freed_bytes,
        })
    }

    pub fn open_storage_path(&self, target: &str) -> Result<(), String> {
        let path = match target {
            "logs" => self.paths.logs_dir.clone(),
            "data" => self.paths.data_dir.clone(),
            "engines" => self
                .config()
                .engines_root()
                .unwrap_or_else(|| self.paths.data_dir.clone()),
            _ => self
                .effective_models_dir()
                .ok_or_else(|| "尚未设置模型目录".to_string())?,
        };
        if !path.exists() {
            std::fs::create_dir_all(&path).map_err(|e| format!("无法创建目录：{e}"))?;
        }
        open_folder(&path)
    }

    fn runtime_dir(&self) -> PathBuf {
        self.paths.data_dir.join("runtime")
    }

    fn runtime_backup_file(&self) -> PathBuf {
        self.runtime_dir().join("strata-previous.bin")
    }

    fn runtime_backup_meta(&self) -> PathBuf {
        self.runtime_dir().join("strata-previous.json")
    }

    fn load_runtime_backup(&self) -> Option<RuntimeBackup> {
        let bytes = std::fs::read(self.runtime_backup_meta()).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    pub fn backup_strata_for_update(&self) -> Option<RuntimeBackup> {
        let cfg = self.config();
        let resolved = strata::resolve_bin_in(&cfg.strata_bin, cfg.engines_root().as_deref());
        let target = std::fs::canonicalize(&resolved).unwrap_or_else(|_| PathBuf::from(&resolved));
        let meta = std::fs::metadata(&target).ok()?;
        if !meta.is_file() {
            return None;
        }
        let version = {
            let mut cmd = strata::std_command(&target.to_string_lossy());
            cmd.arg("--version");
            crate::process::std_no_window(&mut cmd);
            cmd.output().ok().and_then(|o| {
                if !o.status.success() {
                    return None;
                }
                let text = crate::process::decode_output(&o.stdout);
                crate::install::extract_version(&text).or_else(|| {
                    let trimmed = text.trim();
                    if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed.lines().next().unwrap_or(trimmed).to_string())
                    }
                })
            })
        };
        let Some(version) = version else {
            return None;
        };
        let dir = self.runtime_dir();
        if std::fs::create_dir_all(&dir).is_err() {
            return None;
        }
        let backup_path = self.runtime_backup_file();
        if std::fs::copy(&target, &backup_path).is_err() {
            return None;
        }
        let record = RuntimeBackup {
            version: version.clone(),
            target_path: target.to_string_lossy().to_string(),
            saved_at: Utc::now().timestamp(),
        };
        let json = serde_json::to_vec_pretty(&record).ok()?;
        if std::fs::write(self.runtime_backup_meta(), json).is_err() {
            return None;
        }
        self.logs.log(
            "INFO",
            "runtime",
            "RUNTIME_BACKUP",
            format!("version={version} target={}", record.target_path),
        );
        Some(record)
    }

    pub async fn runtime_info(&self) -> RuntimeInfo {
        let cfg = self.config();
        let bin = strata::resolve_bin_in(&cfg.strata_bin, cfg.engines_root().as_deref());
        let probe = StrataProvider::new(bin, Vec::new()).probe().await;
        let prev = self.load_runtime_backup();
        let file_ok = self.runtime_backup_file().is_file();
        let current = if probe.available { probe.version.clone() } else { None };
        let can_rollback = file_ok
            && prev
                .as_ref()
                .map(|p| {
                    current
                        .as_deref()
                        .map(|c| !c.contains(p.version.as_str()))
                        .unwrap_or(true)
                })
                .unwrap_or(false);
        RuntimeInfo {
            available: probe.available,
            version: probe.version,
            detail: probe.detail,
            previous_version: prev.as_ref().map(|p| p.version.clone()),
            previous_saved_at: prev.as_ref().map(|p| p.saved_at),
            can_rollback,
        }
    }

    pub async fn rollback_strata(&self) -> Result<Snapshot, String> {
        let backup = self
            .load_runtime_backup()
            .ok_or_else(|| "没有可回滚的上一版本".to_string())?;
        let backup_file = self.runtime_backup_file();
        if !backup_file.is_file() {
            return Err("上一版本备份文件不存在".into());
        }
        let target = PathBuf::from(&backup.target_path);
        let was_running = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if was_running {
            let _ = self.stop_service().await;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("无法准备目标目录：{e}"))?;
        }
        let mut tmp_name = target
            .file_name()
            .map(|n| n.to_os_string())
            .unwrap_or_default();
        tmp_name.push(".rollback.tmp");
        let tmp = target.with_file_name(tmp_name);
        std::fs::copy(&backup_file, &tmp).map_err(|e| format!("无法写入回滚文件：{e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
        }
        if target.exists() {
            let _ = std::fs::remove_file(&target);
        }
        std::fs::rename(&tmp, &target).map_err(|e| format!("无法替换 Strata 可执行文件：{e}"))?;
        let probe = self.strata_probe().await;
        if !probe.available {
            let msg = probe.detail.unwrap_or_else(|| "回滚后无法运行 Strata".into());
            self.logs.log("ERROR", "runtime", "RUNTIME_ROLLBACK_FAILED", msg.clone());
            return Err(format!("回滚已写入，但 Strata 无法运行：{msg}"));
        }
        self.logs.log(
            "INFO",
            "runtime",
            "RUNTIME_ROLLBACK",
            format!("version={}", backup.version),
        );
        if was_running {
            let _ = self.start_service().await;
        }
        Ok(self.snapshot())
    }

    /// One-click LAN firewall fix. Generates the allow rule and launches an
    /// elevated PowerShell script through Windows UAC; the user must confirm
    /// the prompt. Never runs silently and never accepts a command from the
    /// client — the script is derived only from the current executable path and
    /// configured local port. Re-probes the firewall afterwards.
    pub async fn fix_lan_firewall(&self) -> Result<Snapshot, String> {
        let _guard = self.fix_lock.lock().await;
        let cfg = self.config();
        let exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
        if let Err(e) = apply_lan_firewall_fix(&exe, cfg.local_port).await {
            self.logs.log("WARN", "app", "LAN_FIREWALL_FIX_FAILED", e.clone());
            return Err(e);
        }
        let fresh = diagnose_lan_firewall(Some(exe), cfg.local_port, crate::config::lan_ipv4()).await;
        {
            let mut c = self.lan_diag.lock().unwrap_or_else(|e| e.into_inner());
            c.value = fresh.clone();
            c.checked_at = Some(Instant::now());
            c.probing = false;
        }
        if let Some(fw) = &fresh {
            if fw.firewall && (fw.blocked || !fw.allowed) {
                let msg = format!(
                    "修复命令已执行，但诊断仍显示被拦截（profile={} blocked={} allowed={}），请检查域策略或第三方安全软件",
                    fw.profile.as_deref().unwrap_or("-"),
                    fw.blocked,
                    fw.allowed
                );
                self.logs.log("WARN", "app", "LAN_FIREWALL_FIX_UNVERIFIED", msg.clone());
                return Err(msg);
            }
        }
        self.logs
            .log("INFO", "app", "LAN_FIREWALL_FIXED", format!("port={}", cfg.local_port));
        Ok(self.snapshot())
    }

    pub fn update_config(&self, next: AppConfig) -> Result<Snapshot, String> {
        let old = self.config();
        let next = next.sanitize();
        self.persist_config(&next)?;
        crate::telemetry::set_retention_days(next.log_retention_days);
        self.downloads.configure(
            &next.download_proxy,
            next.download_concurrency,
            next.download_segments,
        );
        *self.config.write().unwrap_or_else(|e| e.into_inner()) = next.clone();
        if old.remote_enabled != next.remote_enabled {
            let running = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
            if !running {
                self.reset_remote_idle(next.remote_enabled);
            }
        }
        if old.local_port != next.local_port {
            let mut c = self.lan_diag.lock().unwrap_or_else(|e| e.into_inner());
            c.checked_at = None;
            if old.local_port != next.local_port && self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                self.logs.log("WARN", "app", "CONFIG_RESTART_REQUIRED", "端口变更将在下次启动服务时生效");
            }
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

    /// Ask the local model to explain the current problem in plain words.
    /// Calls FineStar's own loopback gateway, so no extra setup is needed.
    pub async fn diagnose(&self) -> Result<String, String> {
        let state = self.machine.lock().unwrap_or_else(|e| e.into_inner()).state();
        if state != ServiceState::Available {
            return Err("模型服务未就绪，暂时无法使用本地模型诊断".into());
        }
        let cfg = self.config();
        let snap = self.snapshot();
        let mut ctx = String::new();
        ctx.push_str(&format!("服务状态: {}\n", snap.state));
        ctx.push_str(&format!("模型: {}\n", snap.model_name));
        if let Some(e) = &snap.error {
            ctx.push_str(&format!("最近错误: {e}\n"));
        }
        ctx.push_str(&format!(
            "远程状态: {} ({})\n",
            snap.remote.state,
            snap.remote.detail.clone().unwrap_or_default()
        ));
        if let Some(url) = &snap.remote_base_url {
            ctx.push_str(&format!("远程地址: {url}\n"));
        }
        if let Some(fw) = &snap.lan_firewall {
            ctx.push_str(&format!("防火墙: blocked={} allowed={}\n", fw.blocked, fw.allowed));
        }
        ctx.push_str("最近日志:\n");
        for row in self.logs.recent(30) {
            let msg: String = row.message.chars().take(200).collect();
            ctx.push_str(&format!("[{}] {} {} {}\n", row.level, row.component, row.event, msg));
        }
        let prompt = format!(
            "你是 FineStar 的本地诊断助手。下面是一台电脑上 FineStar 的状态和日志。请用简短、直白的中文说明最可能的原因，并给出用户可执行的下一步（最多 3 条）。不要编造未出现的信息。\n\n{ctx}"
        );
        let url = format!("{}/chat/completions", cfg.local_base_url());
        let body = serde_json::json!({
            "model": cfg.model_name,
            "messages": [{ "role": "user", "content": prompt }],
            "max_tokens": 350,
            "temperature": 0.2,
            "stream": false
        });
        let mut req = self
            .http
            .post(&url)
            .timeout(Duration::from_secs(90))
            .header("content-type", "application/json")
            .body(body.to_string());
        if let Some(key) = self.raw_api_key().filter(|k| !k.trim().is_empty()) {
            req = req.bearer_auth(key);
        }
        let resp = req.send().await.map_err(|e| format!("本地模型调用失败：{e}"))?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|e| format!("本地模型响应读取失败：{e}"))?;
        let value: serde_json::Value =
            serde_json::from_slice(&bytes).map_err(|e| format!("本地模型响应无法解析：{e}"))?;
        if !status.is_success() {
            let detail = value
                .get("error")
                .and_then(|e| e.get("message").and_then(|m| m.as_str()).or_else(|| e.as_str()))
                .unwrap_or("模型返回错误");
            return Err(format!("本地模型调用失败：{detail}"));
        }
        let advice = value
            .pointer("/choices/0/message/content")
            .and_then(|c| c.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "本地模型没有给出诊断结果".to_string())?;
        self.logs.log("INFO", "app", "DIAGNOSE_OK", "本地模型已完成诊断".to_string());
        Ok(advice)
    }

    /// Windows firewall diagnosis for the remote ingress port (100.x listener).
    pub async fn remote_firewall(&self) -> Option<LanFirewall> {
        let cfg = self.config();
        let exe = std::env::current_exe().ok();
        let mut view = diagnose_lan_firewall(exe.clone(), cfg.remote_ingress_port, None).await?;
        // The allow rule may be hidden from the COM enumeration (policy / profile
        // quirks) even after the user approved the fix. Keep that decision so the
        // banner does not come back on every launch unless the exe or port changes
        // or an explicit block rule is active.
        let exe_text = exe.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        let acked = firewall_ack_matches(
            cfg.remote_firewall_port,
            &cfg.remote_firewall_exe,
            cfg.remote_ingress_port,
            &exe_text,
        );
        if view.firewall && !view.blocked && !view.allowed && acked {
            view.allowed = true;
        }
        // If the probe already sees an active allow rule (for example one the
        // user added earlier), remember it so later launches never ask again.
        if view.firewall && view.allowed && !view.blocked && !acked && !exe_text.is_empty() {
            let mut next = self.config();
            next.remote_firewall_port = next.remote_ingress_port;
            next.remote_firewall_exe = exe_text;
            if self.persist_config(&next).is_ok() {
                *self.config.write().unwrap_or_else(|e| e.into_inner()) = next;
            }
        }
        Some(view)
    }

    /// Ask the OS for admin rights once and allow inbound traffic on the remote
    /// ingress port. The rule is derived only from the current exe and port.
    pub async fn fix_remote_firewall(&self) -> Result<(), String> {
        let _guard = self.fix_lock.lock().await;
        let cfg = self.config();
        let exe = std::env::current_exe().map_err(|e| format!("无法定位当前程序：{e}"))?;
        if let Err(e) = apply_lan_firewall_fix(&exe, cfg.remote_ingress_port).await {
            self.logs.log("WARN", "app", "REMOTE_FIREWALL_FIX_FAILED", e.clone());
            return Err(e);
        }
        let mut next = self.config();
        next.remote_firewall_port = next.remote_ingress_port;
        next.remote_firewall_exe = exe.to_string_lossy().into_owned();
        if let Err(e) = self.persist_config(&next) {
            self.logs.log("WARN", "app", "REMOTE_FIREWALL_ACK_SAVE_FAILED", e.clone());
        } else {
            *self.config.write().unwrap_or_else(|e| e.into_inner()) = next;
        }
        self.logs.log(
            "INFO",
            "app",
            "REMOTE_FIREWALL_FIXED",
            format!("port={}", cfg.remote_ingress_port),
        );
        Ok(())
    }

    pub async fn tailscale_status(&self) -> TailscaleStatus {
        let cfg = self.config();
        TailscaleProvider::new(cfg.tailscale_bin).status().await
    }

    pub async fn open_tailscale_login(&self) -> Result<bool, String> {
        let cfg = self.config();
        let ts = TailscaleProvider::new(cfg.tailscale_bin);
        Ok(ts.open_login().await)
    }

    pub async fn start_tailscale(&self) -> Result<TailscaleStatus, String> {
        let cfg = self.config();
        let ts = TailscaleProvider::new(cfg.tailscale_bin);
        self.logs.log("INFO", "tailscale", "TS_START", "启动宿主机 Tailscale");
        let res = ts.start().await;
        match &res {
            Ok(st) if st.ready() => self.logs.log("INFO", "tailscale", "TS_START_OK", format!("dns={}", st.dns_name.clone().unwrap_or_default())),
            Ok(st) => self.logs.log("WARN", "tailscale", "TS_START_PENDING", st.detail.clone().unwrap_or_else(|| "等待登录".into())),
            Err(e) => self.logs.log("ERROR", "tailscale", "TS_START_FAILED", e.clone()),
        }
        res
    }

    async fn strata_tuned_preset(&self, cfg: &AppConfig) -> Option<String> {
        let bin = strata::resolve_bin_in(&cfg.strata_bin, cfg.engines_root().as_deref());
        let mut cmd = strata::tokio_command(&bin);
        cmd.args(["presets", "status", cfg.model_profile.trim(), "--output", "json"])
            .kill_on_drop(true)
            .env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8");
        crate::process::tokio_no_window(&mut cmd);
        let out = tokio::time::timeout(Duration::from_secs(15), cmd.output()).await.ok()?.ok()?;
        if !out.status.success() {
            return None;
        }
        let text = crate::process::decode_output(&out.stdout);
        let start = text.find('{')?;
        let v: serde_json::Value = serde_json::from_str(&text[start..]).ok()?;
        let active = v.get("active")?;
        if active.is_null() {
            return None;
        }
        if v.get("state").and_then(|s| s.as_str()) == Some("hard") {
            return None;
        }
        Some(
            active
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("已保存的调优")
                .to_string(),
        )
    }

    fn tune_marker_path(&self) -> PathBuf {
        self.paths.data_dir.join("tune-marker.json")
    }

    fn profile_mtime(path: &str) -> Option<u64> {
        std::fs::metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs())
    }

    fn tune_marker_matches(&self, cfg: &AppConfig) -> bool {
        let Ok(raw) = std::fs::read_to_string(self.tune_marker_path()) else {
            return false;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) else {
            return false;
        };
        v.get("profile").and_then(|x| x.as_str()) == Some(cfg.model_profile.trim())
            && v.get("profile_mtime").and_then(|x| x.as_u64()) == Self::profile_mtime(cfg.model_profile.trim())
            && v.get("model_path").and_then(|x| x.as_str()) == Some(cfg.model_path.trim())
    }

    fn save_tune_marker(&self, cfg: &AppConfig) {
        let payload = serde_json::json!({
            "profile": cfg.model_profile.trim(),
            "profile_mtime": Self::profile_mtime(cfg.model_profile.trim()),
            "model_path": cfg.model_path.trim(),
            "date": Utc::now().to_rfc3339(),
        });
        if let Ok(text) = serde_json::to_string_pretty(&payload) {
            let _ = std::fs::write(self.tune_marker_path(), text);
        }
    }

    fn read_tune_progress(&self, status_path: &Path) {
        let Ok(text) = std::fs::read_to_string(status_path) else {
            return;
        };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
            return;
        };
        let msg = v
            .get("message")
            .and_then(|x| x.as_str())
            .unwrap_or("正在测量…");
        let done = v.get("runs_done").and_then(|x| x.as_u64()).unwrap_or(0);
        let planned = v.get("runs_planned").and_then(|x| x.as_u64()).unwrap_or(0);
        let mins = v.get("minutes_left").and_then(|x| x.as_u64());
        let mut line = format!("启动前调优：{msg}");
        if planned > 0 {
            line.push_str(&format!("（第 {}/{} 轮", (done + 1).min(planned), planned));
            if let Some(m) = mins {
                line.push_str(&format!("，约剩 {m} 分钟"));
            }
            line.push('）');
        }
        *self.start_message.lock().unwrap_or_else(|e| e.into_inner()) = Some(line);
    }

    /// Tune the Strata engine before starting it, once per model/PC. Strata saves the result
    /// as a preset that `serve --profile` applies automatically; later starts reuse it.
    async fn maybe_pretune(&self, cfg: &AppConfig, run_id: &str) {
        if cfg.model_profile.trim().is_empty() {
            return;
        }
        if let Some(name) = self.strata_tuned_preset(cfg).await {
            self.logs.log("INFO", "strata", "TUNE_CACHED", format!("使用已保存的调优预设：{name}"));
            return;
        }
        if self.tune_marker_matches(cfg) {
            self.logs.log("INFO", "strata", "TUNE_CACHED", "已调优（当前设置最快），跳过");
            return;
        }
        let status_path = self.paths.logs_dir.join("tune-status.json");
        let _ = std::fs::remove_file(&status_path);
        let log_path = self.paths.logs_dir.join(format!("tune-{run_id}.log"));
        let out_file = match std::fs::File::create(&log_path) {
            Ok(f) => f,
            Err(e) => {
                self.logs.log("WARN", "strata", "TUNE_SKIP", format!("无法创建调优日志：{e}"));
                return;
            }
        };
        let err_file = match out_file.try_clone() {
            Ok(f) => f,
            Err(e) => {
                self.logs.log("WARN", "strata", "TUNE_SKIP", format!("无法创建调优日志：{e}"));
                return;
            }
        };
        let bin = strata::resolve_bin_in(&cfg.strata_bin, cfg.engines_root().as_deref());
        let mut cmd = strata::tokio_command(&bin);
        cmd.arg("tune")
            .arg("auto")
            .arg(cfg.model_profile.trim())
            .args(["--mode", "quick", "--output", "json", "--status-file"])
            .arg(&status_path);
        if !cfg.model_name.trim().is_empty() {
            cmd.args(["--name", cfg.model_name.trim()]);
        }
        if let Some(endpoint) = crate::accel::effective_hf_endpoint(&cfg.hf_endpoint) {
            cmd.env("HF_ENDPOINT", endpoint);
        }
        cmd.env("PYTHONUTF8", "1")
            .env("PYTHONIOENCODING", "utf-8")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::from(out_file))
            .stderr(std::process::Stdio::from(err_file))
            .kill_on_drop(true);
        crate::process::tokio_no_window(&mut cmd);
        *self.start_message.lock().unwrap_or_else(|e| e.into_inner()) =
            Some("启动前调优：正在寻找最快设置（首次可能需要等待一段时间，结果会自动记住）…".into());
        self.logs.log(
            "INFO",
            "strata",
            "TUNE_START",
            format!("profile={} mode=quick", cfg.model_profile.trim()),
        );
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                self.logs.log("WARN", "strata", "TUNE_SKIP", format!("无法启动调优：{e}"));
                *self.start_message.lock().unwrap_or_else(|e| e.into_inner()) = None;
                return;
            }
        };
        let deadline = Instant::now() + Duration::from_secs(3 * 3600);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if status.success() {
                        self.save_tune_marker(cfg);
                        self.logs.log(
                            "INFO",
                            "strata",
                            "TUNE_DONE",
                            format!("调优完成，结果已记住；日志 {}", log_path.display()),
                        );
                    } else {
                        self.logs.log(
                            "WARN",
                            "strata",
                            "TUNE_FAILED",
                            format!("调优未完成（{status}），使用当前设置启动；日志 {}", log_path.display()),
                        );
                    }
                    break;
                }
                Ok(None) => {}
                Err(e) => {
                    self.logs.log("WARN", "strata", "TUNE_FAILED", format!("无法读取调优状态：{e}"));
                    break;
                }
            }
            if Instant::now() >= deadline {
                let _ = child.kill().await;
                self.logs.log("WARN", "strata", "TUNE_TIMEOUT", "调优超过 3 小时已中止，使用当前设置启动");
                break;
            }
            self.read_tune_progress(&status_path);
            tokio::time::sleep(Duration::from_millis(1000)).await;
        }
        *self.start_message.lock().unwrap_or_else(|e| e.into_inner()) = Some("正在加载模型…".into());
    }

    pub async fn strata_probe(&self) -> strata::StrataProbe {
        let cfg = self.config();
        let bin = strata::resolve_bin_in(&cfg.strata_bin, cfg.engines_root().as_deref());
        StrataProvider::new(bin, cfg.strata_args).probe().await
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
                    ready: p.is_file() && (is_strata || models::gguf_files_complete(p)),
                    launchable: (engine == "llama.cpp" && models::gguf_files_complete(p)) || profile.is_some(),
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

    pub fn media(&self) -> &Arc<MediaService> {
        &self.media
    }

    pub fn gpu(&self) -> &Arc<GpuArbiter> {
        &self.gpu
    }

    pub fn llm_gpu_conflict(&self) -> Option<crate::gpu::GpuLease> {
        let device = self.config().llm_gpu_device.unwrap_or(0);
        match self.gpu.request(GpuOwner::Llm, device, "LLM 服务") {
            LeaseResult::Granted(_) => None,
            LeaseResult::Busy { holder } => Some(holder),
        }
    }

    pub fn llm_is_busy(&self) -> bool {
        let running = self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        if !running {
            return false;
        }
        let active = self.live.snapshot().active_streams.unwrap_or(0);
        active > 0 || matches!(self.machine.lock().unwrap_or_else(|e| e.into_inner()).state(), ServiceState::Preparing | ServiceState::Starting | ServiceState::LoadingModel)
    }

    pub fn media_settings(&self) -> MediaSettings {
        let cfg = self.config();
        MediaSettings {
            tela_bin: cfg.media_tela_bin.clone(),
            models_dir: cfg.media_models_dir.clone(),
            output_dir: cfg.media_output_dir.clone(),
            gpu_mode: cfg.media_gpu_mode.clone(),
            gpu_device: cfg.media_gpu_device,
            llm_device: cfg.llm_gpu_device,
            auto_yield: cfg.media_auto_yield,
            ffmpeg_dir: cfg.media_ffmpeg_dir.clone(),
            vram_budget_gb: cfg.media_vram_budget_gb,
            setup_done: cfg.media_setup_done,
            remote_max_queued: cfg.media_remote_max_queued,
            remote_priority: cfg.media_remote_priority,
            upload_max_mb: cfg.media_upload_max_mb,
        }
    }

    /// Wire the media service to this runtime and start its queue worker.
    pub fn attach_media(self: &Arc<Self>) {
        let host: Arc<dyn MediaHost> = Arc::new(RuntimeMediaHost {
            rt: Arc::downgrade(self),
        });
        self.media.attach_host(host);
        self.media.start_worker();
        let media = self.media.clone();
        tokio::spawn(async move {
            let _ = media.probe_engine().await;
        });
    }

    pub async fn shutdown_media(&self) {
        self.media.shutdown().await;
    }
}

struct RuntimeMediaHost {
    rt: std::sync::Weak<AppRuntime>,
}

impl MediaHost for RuntimeMediaHost {
    fn media_settings(&self) -> MediaSettings {
        match self.rt.upgrade() {
            Some(rt) => rt.media_settings(),
            None => MediaSettings::default(),
        }
    }

    fn llm_status(&self) -> LlmStatus {
        match self.rt.upgrade() {
            Some(rt) => LlmStatus {
                running: rt.running.lock().unwrap_or_else(|e| e.into_inner()).is_some(),
                busy: rt.llm_is_busy(),
            },
            None => LlmStatus::default(),
        }
    }

    fn stop_llm(&self) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        let rt = self.rt.upgrade();
        Box::pin(async move {
            if let Some(rt) = rt {
                let _ = rt.stop_service().await;
            }
        })
    }

    fn log_event(&self, level: &str, event: &str, message: String) {
        if let Some(rt) = self.rt.upgrade() {
            rt.logs.log(level, "media", event, message);
        }
    }

    fn data_dir(&self) -> PathBuf {
        self.rt
            .upgrade()
            .map(|rt| rt.paths.data_dir.clone())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    fn engines_dir(&self) -> Option<PathBuf> {
        self.rt.upgrade().and_then(|rt| rt.config().engines_root())
    }

    fn hf_endpoint(&self) -> String {
        self.rt
            .upgrade()
            .map(|rt| rt.config().hf_endpoint)
            .unwrap_or_else(|| crate::accel::DEFAULT_HF_ENDPOINT.to_string())
    }

    fn github_mirror(&self) -> String {
        self.rt
            .upgrade()
            .map(|rt| rt.config().github_mirror)
            .unwrap_or_else(|| "ghspeed".to_string())
    }

    fn downloads(&self) -> DownloadManager {
        match self.rt.upgrade() {
            Some(rt) => rt.downloads().clone(),
            None => DownloadManager::new(&self.data_dir()),
        }
    }

    fn set_media_tela_bin(&self, path: String) -> Result<(), String> {
        let Some(rt) = self.rt.upgrade() else {
            return Err("服务未就绪".into());
        };
        let mut cfg = rt.config();
        cfg.media_tela_bin = path;
        rt.update_config(cfg).map(|_| ())
    }

    fn set_media_ffmpeg_dir(&self, path: String) -> Result<(), String> {
        let Some(rt) = self.rt.upgrade() else {
            return Err("服务未就绪".into());
        };
        let mut cfg = rt.config();
        cfg.media_ffmpeg_dir = path;
        rt.update_config(cfg).map(|_| ())
    }
}
