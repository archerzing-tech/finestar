use super::catalog::{self, BundleStatus, CatalogView};
use super::compiler::{self, CompileCtx};
use super::recipe::{MediaKind, MediaRecipe, RecipeIssue};
use super::store::{now_secs, MediaAssetRow, MediaJobRow, MediaOutputRow, MediaStore, NewJob};
use super::tela::{self, RenderRequest, TelaDoctor, TelaProbe};
use crate::gpu::{GpuArbiter, GpuOwner, GpuView, LeaseResult};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use tokio::sync::Notify;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct MediaSettings {
    pub tela_bin: String,
    pub models_dir: String,
    pub output_dir: String,
    pub gpu_mode: String,
    pub gpu_device: Option<u32>,
    pub llm_device: Option<u32>,
    pub auto_yield: bool,
    pub ffmpeg_dir: String,
    pub vram_budget_gb: Option<u32>,
    pub setup_done: bool,
    pub remote_max_queued: u32,
    pub remote_priority: i64,
    pub upload_max_mb: u64,
}

impl MediaSettings {
    pub fn media_device(&self) -> u32 {
        self.gpu_device.unwrap_or(0)
    }
    pub fn llm_device(&self) -> u32 {
        self.llm_device.unwrap_or(0)
    }
}

#[derive(Clone, Copy, Debug, Serialize, Default)]
pub struct LlmStatus {
    pub running: bool,
    pub busy: bool,
}

pub trait MediaHost: Send + Sync {
    fn media_settings(&self) -> MediaSettings;
    fn llm_status(&self) -> LlmStatus;
    fn stop_llm(&self) -> Pin<Box<dyn Future<Output = ()> + Send>>;
    fn log_event(&self, level: &str, event: &str, message: String);
    fn data_dir(&self) -> PathBuf;
    /// Folder chosen by the user for downloaded engines (tela, FFmpeg).
    fn engines_dir(&self) -> Option<PathBuf> {
        None
    }
    fn hf_endpoint(&self) -> String {
        crate::accel::DEFAULT_HF_ENDPOINT.to_string()
    }
    fn github_mirror(&self) -> String {
        "ghspeed".to_string()
    }
    fn downloads(&self) -> crate::downloads::DownloadManager {
        crate::downloads::DownloadManager::new(&self.data_dir())
    }
    fn set_media_tela_bin(&self, path: String) -> Result<(), String>;
    fn set_media_ffmpeg_dir(&self, path: String) -> Result<(), String>;
}

#[derive(Clone, Debug, Serialize)]
pub struct PreflightItem {
    pub level: &'static str,
    pub code: String,
    pub message: String,
}

impl From<RecipeIssue> for PreflightItem {
    fn from(i: RecipeIssue) -> Self {
        Self {
            level: i.level,
            code: i.code,
            message: i.message,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct JobCounts {
    pub queued: u64,
    pub running: u64,
}

#[derive(Clone, Debug, Serialize)]
pub struct MediaReadiness {
    pub platform_ok: bool,
    pub env_ok: bool,
    pub env_detail: String,
    pub engine_ready: bool,
    pub engine_detail: String,
    pub engine_latest_version: String,
    pub engine_update_available: bool,
    pub ffmpeg_ready: bool,
    pub ffmpeg_detail: String,
    pub models_ready: bool,
    pub installed_models: usize,
    pub total_models: usize,
    pub recommended_bundle: String,
    pub ready_bundles: Vec<String>,
    pub ready: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct EngineSetup {
    pub state: String,
    pub version: String,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub message: Option<String>,
}

impl Default for EngineSetup {
    fn default() -> Self {
        Self {
            state: "idle".into(),
            version: catalog::LATEST_ENGINE_VERSION.into(),
            downloaded_bytes: 0,
            total_bytes: 0,
            message: None,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ModelDownloadView {
    pub active: bool,
    pub queued: usize,
    pub model_id: Option<String>,
    pub display_name: Option<String>,
    pub state: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct SetupStep {
    pub id: String,
    pub state: String,
    pub detail: String,
    pub action: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct MediaSnapshot {
    pub platform_supported: bool,
    pub platform_detail: String,
    pub engine: TelaProbe,
    pub doctor_ok: Option<bool>,
    pub gpu: GpuView,
    pub settings: MediaSettings,
    pub models_dir: String,
    pub output_dir: String,
    pub queue_paused: bool,
    pub counts: JobCounts,
    pub readiness: MediaReadiness,
    pub catalog_ready: Vec<BundleStatus>,
    pub engine_setup: EngineSetup,
    pub ffmpeg_setup: EngineSetup,
    pub model_download: ModelDownloadView,
}

#[derive(Clone, Debug)]
pub enum SubmitError {
    Invalid(Vec<PreflightItem>),
    Storage(String),
}

struct RunningJob {
    id: String,
    cancel: Arc<AtomicBool>,
}

pub struct MediaService {
    pub store: Arc<MediaStore>,
    pub gpu: Arc<GpuArbiter>,
    host: RwLock<Option<Arc<dyn MediaHost>>>,
    notify: Notify,
    cancel_flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    queue_paused: AtomicBool,
    running: Mutex<Option<RunningJob>>,
    worker_started: AtomicBool,
    probe_cache: RwLock<TelaProbe>,
    doctor_ok: RwLock<Option<bool>>,
    engine_setup: Mutex<EngineSetup>,
    ffmpeg_setup: Mutex<EngineSetup>,
    model_queue: Mutex<VecDeque<String>>,
    model_worker: AtomicBool,
}

pub fn new_job_id() -> String {
    use rand::RngCore;
    let mut buf = [0u8; 8];
    rand::thread_rng().fill_bytes(&mut buf);
    buf.iter().map(|b| format!("{b:02x}")).collect()
}

fn platform_supported() -> (bool, String) {
    if cfg!(target_os = "macos") {
        (false, "创作台仅支持 Windows / Linux + NVIDIA 显卡".into())
    } else {
        (true, String::new())
    }
}

fn asset_path(data_dir: &Path, asset: &MediaAssetRow) -> PathBuf {
    data_dir
        .join("media")
        .join("inputs")
        .join(&asset.id)
        .join(&asset.filename)
}

fn today_dir() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

impl MediaService {
    pub fn new(store: Arc<MediaStore>, gpu: Arc<GpuArbiter>) -> Arc<Self> {
        let _ = store.recover_interrupted();
        Arc::new(Self {
            store,
            gpu,
            host: RwLock::new(None),
            notify: Notify::new(),
            cancel_flags: Mutex::new(HashMap::new()),
            queue_paused: AtomicBool::new(false),
            running: Mutex::new(None),
            worker_started: AtomicBool::new(false),
            probe_cache: RwLock::new(TelaProbe::default()),
            doctor_ok: RwLock::new(None),
            engine_setup: Mutex::new(EngineSetup::default()),
            ffmpeg_setup: Mutex::new(EngineSetup::default()),
            model_queue: Mutex::new(VecDeque::new()),
            model_worker: AtomicBool::new(false),
        })
    }

    pub fn attach_host(&self, host: Arc<dyn MediaHost>) {
        *self.host.write().unwrap_or_else(|e| e.into_inner()) = Some(host);
    }

    fn host(&self) -> Option<Arc<dyn MediaHost>> {
        self.host.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn settings(&self) -> MediaSettings {
        self.host().map(|h| h.media_settings()).unwrap_or_default()
    }

    pub fn data_dir(&self) -> PathBuf {
        self.host()
            .map(|h| h.data_dir())
            .unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn output_dir(&self) -> PathBuf {
        let s = self.settings();
        if !s.output_dir.trim().is_empty() {
            return PathBuf::from(s.output_dir.trim());
        }
        self.data_dir().join("media").join("outputs")
    }

    /// Root for downloaded runtimes: the user's engines folder when set,
    /// otherwise `<data_dir>/runtime` (the historical default).
    pub fn runtime_root(&self) -> PathBuf {
        self.host()
            .and_then(|h| h.engines_dir())
            .unwrap_or_else(|| self.data_dir().join("runtime"))
    }

    pub fn models_dir(&self) -> PathBuf {
        tela::models_dir(&self.settings().models_dir)
    }

    fn log(&self, level: &str, event: &str, message: impl Into<String>) {
        if let Some(h) = self.host() {
            h.log_event(level, event, message.into());
        }
    }

    pub fn gpu_view(&self) -> GpuView {
        let s = self.settings();
        GpuView {
            mode: s.gpu_mode.clone(),
            llm_device: s.llm_device(),
            media_device: s.media_device(),
            leases: self.gpu.leases(),
            gpus: self.gpu.gpus(),
        }
    }

    pub async fn probe_engine(&self) -> TelaProbe {
        let probe = tela::probe(&self.settings().tela_bin).await;
        *self.probe_cache.write().unwrap_or_else(|e| e.into_inner()) = probe.clone();
        probe
    }

    pub fn cached_probe(&self) -> TelaProbe {
        self.probe_cache.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub async fn doctor(&self) -> TelaDoctor {
        let s = self.settings();
        let ffmpeg_dir = self.effective_ffmpeg_dir();
        let doc = tela::doctor(&s.tela_bin, &self.models_dir(), &ffmpeg_dir).await;
        *self.doctor_ok.write().unwrap_or_else(|e| e.into_inner()) = Some(doc.ok);
        self.log(
            if doc.ok { "INFO" } else { "WARN" },
            "MEDIA_DOCTOR",
            doc.detail.clone().unwrap_or_else(|| "ok".into()),
        );
        doc
    }

    pub fn snapshot(&self) -> MediaSnapshot {
        let s = self.settings();
        let (platform_supported, platform_detail) = platform_supported();
        let counts = self.store.list_jobs(None, 500).map(|jobs| {
            let queued = jobs.iter().filter(|j| j.status == "queued").count() as u64;
            let running = jobs
                .iter()
                .filter(|j| matches!(j.status.as_str(), "preparing" | "running" | "finishing"))
                .count() as u64;
            JobCounts { queued, running }
        }).unwrap_or(JobCounts { queued: 0, running: 0 });
        let engine = self.cached_probe();
        let models_dir = self.models_dir();
        let gpu_view = self.gpu_view();
        let bundles: Vec<BundleStatus> = catalog::bundles()
            .iter()
            .map(|b| catalog::bundle_status(b, &models_dir))
            .collect();
        let installed_models = catalog::models()
            .iter()
            .filter(|m| catalog::model_installed(&models_dir, m))
            .count();
        let ready_bundles: Vec<String> = bundles
            .iter()
            .filter(|b| b.ready)
            .map(|b| b.id.to_string())
            .collect();
        let models_ready = !ready_bundles.is_empty();
        let engine_ready = engine.available;
        let ffmpeg_dir = self.effective_ffmpeg_dir();
        let ffmpeg_ready = !ffmpeg_dir.trim().is_empty();
        let ffmpeg_detail = if ffmpeg_ready {
            format!("FFmpeg 已就绪（{}）", ffmpeg_dir)
        } else {
            "未找到 FFmpeg，请下载或配置目录".into()
        };
        let env_ok = platform_supported && !gpu_view.gpus.is_empty() && ffmpeg_ready;
        let env_detail = if !platform_supported {
            platform_detail.clone()
        } else if gpu_view.gpus.is_empty() {
            "未检测到 NVIDIA 显卡".into()
        } else if ffmpeg_ready {
            format!("NVIDIA 显卡就绪（{} 块）· {}", gpu_view.gpus.len(), ffmpeg_detail)
        } else {
            format!("NVIDIA 显卡就绪（{} 块）· {}", gpu_view.gpus.len(), ffmpeg_detail)
        };
        let engine_update_available = engine
            .version
            .as_deref()
            .map(|v| crate::install::is_newer(catalog::LATEST_ENGINE_VERSION, v))
            .unwrap_or(false);
        let ready = env_ok && engine_ready && ffmpeg_ready && models_ready;
        let readiness = MediaReadiness {
            platform_ok: platform_supported,
            env_ok,
            env_detail,
            engine_ready,
            engine_detail: if engine_ready {
                match engine.version.as_deref() {
                    Some(v) => format!("tela {v} 已就绪"),
                    None => "tela 已就绪".into(),
                }
            } else {
                engine
                    .detail
                    .clone()
                    .unwrap_or_else(|| "未找到 tela 引擎".into())
            },
            engine_latest_version: catalog::LATEST_ENGINE_VERSION.into(),
            engine_update_available,
            ffmpeg_ready,
            ffmpeg_detail,
            models_ready,
            installed_models,
            total_models: catalog::models().len(),
            recommended_bundle: catalog::recommended_bundle(&models_dir).id.to_string(),
            ready_bundles,
            ready,
        };
        let host = self.host();
        let downloads = host.as_ref().map(|h| h.downloads());
        let active_job = downloads
            .as_ref()
            .and_then(|d| d.jobs().into_iter().find(|j| j.id.starts_with("media:")));
        let queued = self.model_queue.lock().unwrap_or_else(|e| e.into_inner()).len();
        let model_download = ModelDownloadView {
            active: self.model_worker.load(Ordering::Relaxed) || active_job.is_some(),
            queued,
            model_id: active_job
                .as_ref()
                .and_then(|j| j.id.strip_prefix("media:").map(|s| s.to_string())),
            display_name: active_job.as_ref().map(|j| j.display_name.clone()),
            state: active_job.as_ref().map(|j| format!("{:?}", j.state).to_lowercase()),
            downloaded_bytes: active_job.as_ref().map(|j| j.downloaded_bytes).unwrap_or(0),
            total_bytes: active_job.as_ref().map(|j| j.total_bytes).unwrap_or(0),
            error: active_job.as_ref().and_then(|j| j.error.clone()),
        };
        MediaSnapshot {
            platform_supported,
            platform_detail,
            engine,
            doctor_ok: *self.doctor_ok.read().unwrap_or_else(|e| e.into_inner()),
            gpu: gpu_view,
            models_dir: models_dir.to_string_lossy().into_owned(),
            output_dir: self.output_dir().to_string_lossy().into_owned(),
            queue_paused: self.queue_paused.load(Ordering::Relaxed),
            settings: s,
            counts,
            readiness,
            catalog_ready: bundles,
            engine_setup: self.engine_setup.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            ffmpeg_setup: self.ffmpeg_setup.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            model_download,
        }
    }

    pub fn catalog_view(&self) -> CatalogView {
        let host = self.host();
        let downloads = host
            .as_ref()
            .map(|h| h.downloads())
            .unwrap_or_else(|| crate::downloads::DownloadManager::new(&self.data_dir()));
        catalog::catalog_view(&self.models_dir(), &downloads)
    }

    pub fn engine_setup(&self) -> EngineSetup {
        self.engine_setup
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_engine_setup(&self, next: EngineSetup) {
        *self.engine_setup.lock().unwrap_or_else(|e| e.into_inner()) = next;
    }

    pub fn effective_ffmpeg_dir(&self) -> String {
        let configured = self.settings().ffmpeg_dir.trim().to_string();
        if !configured.is_empty() {
            return configured;
        }
        let exe = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        let mut roots = vec![self.runtime_root()];
        let legacy = self.data_dir().join("runtime");
        if !roots.contains(&legacy) {
            roots.push(legacy);
        }
        for root in roots {
            if let Some(found) = find_file_recursive(&root.join("ffmpeg"), exe) {
                if let Some(parent) = found.parent() {
                    return parent.to_string_lossy().into_owned();
                }
            }
        }
        if let Some(paths) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&paths) {
                if dir.join(exe).is_file() {
                    return dir.to_string_lossy().into_owned();
                }
            }
        }
        String::new()
    }

    pub fn ffmpeg_setup(&self) -> EngineSetup {
        self.ffmpeg_setup
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn set_ffmpeg_setup(&self, next: EngineSetup) {
        *self.ffmpeg_setup.lock().unwrap_or_else(|e| e.into_inner()) = next;
    }

    pub fn setup_steps(&self) -> Vec<SetupStep> {
        let (platform_ok, _) = platform_supported();
        let snap = self.snapshot();
        let mut steps = Vec::new();
        steps.push(SetupStep {
            id: "platform".into(),
            state: if platform_ok && !snap.gpu.gpus.is_empty() { "ok" } else if !platform_ok { "unsupported" } else { "missing" }.into(),
            detail: snap.readiness.env_detail.clone(),
            action: if platform_ok && snap.gpu.gpus.is_empty() { Some("gpu".into()) } else { None },
        });
        steps.push(SetupStep {
            id: "engine".into(),
            state: if snap.readiness.engine_ready { "ok" } else { "missing" }.into(),
            detail: snap.readiness.engine_detail.clone(),
            action: if snap.readiness.engine_ready { None } else { Some("engine".into()) },
        });
        steps.push(SetupStep {
            id: "ffmpeg".into(),
            state: if snap.readiness.ffmpeg_ready { "ok" } else { "missing" }.into(),
            detail: snap.readiness.ffmpeg_detail.clone(),
            action: if snap.readiness.ffmpeg_ready { None } else { Some("ffmpeg".into()) },
        });
        steps.push(SetupStep {
            id: "cuda".into(),
            state: "warn".into(),
            detail: "需要 NVIDIA 驱动 572+（CUDA 12.8+）；如 tela doctor 报 CUDA 错误，请更新显卡驱动。".into(),
            action: None,
        });
        steps.push(SetupStep {
            id: "models".into(),
            state: if snap.readiness.models_ready { "ok" } else { "missing" }.into(),
            detail: if snap.readiness.models_ready {
                format!("已安装 {}/{} 个模型文件", snap.readiness.installed_models, snap.readiness.total_models)
            } else {
                format!("已安装 {}/{} 个模型文件，至少完成一个套餐", snap.readiness.installed_models, snap.readiness.total_models)
            },
            action: if snap.readiness.models_ready { None } else { Some("models".into()) },
        });
        steps
    }

    pub fn delete_model(&self, model_id: &str) -> Result<(), String> {
        let Some(model) = catalog::find(model_id) else {
            return Err(format!("模型目录中不存在：{model_id}"));
        };
        let models_dir = self.models_dir();
        let managed = catalog::model_path(&models_dir, model);
        let found = catalog::locate_model(&models_dir, model);
        if !managed.is_file() {
            let detail = found
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "文件不存在".into());
            return Err(format!("该模型不在本机模型目录中，不会删除已有文件：{detail}"));
        }
        if self.has_running_job() {
            return Err("有创作任务正在运行，不能删除模型".into());
        }
        let _ = std::fs::remove_file(&managed);
        let _ = std::fs::remove_file(managed.with_extension(
            format!("{}.part", managed.extension().and_then(|s| s.to_str()).unwrap_or("download")),
        ));
        self.log("INFO", "MEDIA_MODEL_DELETED", format!("id={model_id}"));
        Ok(())
    }

    pub fn start_model_downloads(self: &Arc<Self>, ids: Vec<String>) -> Result<Vec<String>, String> {
        let models_dir = self.models_dir();
        let mut accepted = Vec::new();
        let mut queue = self.model_queue.lock().unwrap_or_else(|e| e.into_inner());
        for id in ids {
            let Some(model) = catalog::find(&id) else {
                return Err(format!("模型目录中不存在：{id}"));
            };
            if catalog::model_installed(&models_dir, model) {
                continue;
            }
            let d_id = catalog::download_id(model.id);
            if queue.iter().any(|q| q == &d_id) || accepted.iter().any(|q: &String| q == &d_id) {
                continue;
            }
            queue.push_back(d_id.clone());
            accepted.push(d_id);
        }
        drop(queue);
        if !accepted.is_empty() {
            self.log(
                "INFO",
                "MEDIA_MODEL_QUEUED",
                format!("count={} files={}", accepted.len(), accepted.join(",")),
            );
            self.spawn_model_worker();
        }
        Ok(accepted)
    }

    pub fn start_bundle_download(self: &Arc<Self>, bundle_id: &str) -> Result<Vec<String>, String> {
        let Some(bundle) = catalog::find_bundle(bundle_id) else {
            return Err(format!("未知模型套餐：{bundle_id}"));
        };
        let ids: Vec<String> = bundle.model_ids.iter().map(|s| (*s).to_string()).collect();
        self.start_model_downloads(ids)
    }

    fn spawn_model_worker(self: &Arc<Self>) {
        if self.model_worker.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            me.model_worker_loop().await;
        });
    }

    async fn model_worker_loop(self: Arc<Self>) {
        loop {
            let next = self
                .model_queue
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .pop_front();
            let Some(download_id) = next else {
                self.model_worker.store(false, Ordering::SeqCst);
                if !self.model_queue.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                    self.spawn_model_worker();
                }
                return;
            };
            let Some(model_id) = download_id.strip_prefix("media:") else {
                continue;
            };
            let Some(model) = catalog::find(model_id) else {
                continue;
            };
            let models_dir = self.models_dir();
            if catalog::model_installed(&models_dir, model) {
                continue;
            }
            let Some(host) = self.host() else {
                continue;
            };
            let downloads = host.downloads();
            let hf_endpoint = host.hf_endpoint();
            loop {
                match downloads.start_media(model, &models_dir, &hf_endpoint) {
                    Ok(job) => {
                        self.log(
                            "INFO",
                            "MEDIA_MODEL_DOWNLOAD_STARTED",
                            format!("id={} file={}", model.id, job.file_name),
                        );
                        break;
                    }
                    Err(e) if e.contains("并发") || e.contains("正在下载") => {
                        tokio::time::sleep(std::time::Duration::from_millis(1500)).await;
                    }
                    Err(e) => {
                        self.log("WARN", "MEDIA_MODEL_FAILED", format!("id={} error={e}", model.id));
                        break;
                    }
                }
            }
            let d_id = catalog::download_id(model.id);
            loop {
                let Some(job) = downloads.job(&d_id) else {
                    break;
                };
                match job.state {
                    crate::downloads::DownloadState::Ready => {
                        self.log("INFO", "MEDIA_MODEL_READY", format!("id={} file={}", model.id, job.file_name));
                        break;
                    }
                    crate::downloads::DownloadState::Failed
                    | crate::downloads::DownloadState::Cancelled => {
                        self.log(
                            "WARN",
                            "MEDIA_MODEL_FAILED",
                            format!(
                                "id={} error={}",
                                model.id,
                                job.error.unwrap_or_else(|| "canceled".into())
                            ),
                        );
                        break;
                    }
                    crate::downloads::DownloadState::Paused => {
                        tokio::time::sleep(std::time::Duration::from_millis(1200)).await;
                    }
                    _ => {
                        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                    }
                }
            }
        }
    }

    pub fn start_all_install(self: &Arc<Self>) -> Result<Vec<String>, String> {
        let (platform_ok, platform_detail) = platform_supported();
        let snap = self.snapshot();
        let mut started = Vec::new();
        let mut errors = Vec::new();
        if !snap.readiness.engine_ready {
            if platform_ok {
                match self.start_engine_install() {
                    Ok(()) => started.push("engine".into()),
                    Err(e) => errors.push(e),
                }
            } else {
                errors.push(platform_detail.clone());
            }
        }
        if !snap.readiness.ffmpeg_ready {
            if platform_ok {
                match self.start_ffmpeg_install() {
                    Ok(()) => started.push("ffmpeg".into()),
                    Err(e) => errors.push(e),
                }
            } else {
                errors.push(platform_detail.clone());
            }
        }
        if !snap.readiness.models_ready {
            match self.start_bundle_download(&snap.readiness.recommended_bundle) {
                Ok(queued) => {
                    if !queued.is_empty() {
                        started.push("models".into());
                    }
                }
                Err(e) => errors.push(e),
            }
        }
        if started.is_empty() && !errors.is_empty() {
            return Err(errors.join("；"));
        }
        Ok(started)
    }

    pub fn start_engine_install(self: &Arc<Self>) -> Result<(), String> {
        let (platform_ok, detail) = platform_supported();
        if !platform_ok {
            return Err(detail);
        }
        {
            let current = self.engine_setup.lock().unwrap_or_else(|e| e.into_inner());
            if current.state == "downloading" || current.state == "extracting" {
                return Err("引擎正在下载或安装中".into());
            }
        }
        self.set_engine_setup(EngineSetup {
            state: "downloading".into(),
            version: catalog::LATEST_ENGINE_VERSION.into(),
            downloaded_bytes: 0,
            total_bytes: 0,
            message: None,
        });
        let me = self.clone();
        tokio::spawn(async move {
            me.run_engine_install().await;
        });
        Ok(())
    }

    pub fn start_ffmpeg_install(self: &Arc<Self>) -> Result<(), String> {
        let (platform_ok, detail) = platform_supported();
        if !platform_ok {
            return Err(detail);
        }
        {
            let current = self.ffmpeg_setup.lock().unwrap_or_else(|e| e.into_inner());
            if current.state == "downloading" || current.state == "extracting" {
                return Err("FFmpeg 正在下载或安装中".into());
            }
        }
        self.set_ffmpeg_setup(EngineSetup {
            state: "downloading".into(),
            version: "latest".into(),
            downloaded_bytes: 0,
            total_bytes: 0,
            message: None,
        });
        let me = self.clone();
        tokio::spawn(async move {
            me.run_ffmpeg_install().await;
        });
        Ok(())
    }

    async fn run_ffmpeg_install(self: Arc<Self>) {
        match self.install_ffmpeg_inner().await {
            Ok(path) => {
                self.log("INFO", "MEDIA_FFMPEG_READY", format!("path={path}"));
                if let Some(host) = self.host() {
                    if let Err(e) = host.set_media_ffmpeg_dir(path) {
                        self.set_ffmpeg_setup(EngineSetup {
                            state: "failed".into(),
                            message: Some(e),
                            ..EngineSetup::default()
                        });
                        return;
                    }
                }
                self.set_ffmpeg_setup(EngineSetup {
                    state: "done".into(),
                    message: None,
                    ..EngineSetup::default()
                });
            }
            Err(e) => {
                self.log("WARN", "MEDIA_FFMPEG_FAILED", e.clone());
                self.set_ffmpeg_setup(EngineSetup {
                    state: "failed".into(),
                    message: Some(e),
                    ..EngineSetup::default()
                });
            }
        }
    }

    async fn install_ffmpeg_inner(&self) -> Result<String, String> {
        let (filename, archive_kind) = ffmpeg_asset()?;
        let host = self.host().ok_or_else(|| "服务未就绪".to_string())?;
        let base_dir = self.runtime_root().join("ffmpeg");
        std::fs::create_dir_all(&base_dir).map_err(|e| format!("无法创建 FFmpeg 目录：{e}"))?;
        let archive = base_dir.join(filename);
        let direct = format!(
            "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/{filename}"
        );
        let checksum_direct = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/checksums.sha256";
        let candidates = crate::accel::github_url_candidates(&direct, &host.github_mirror());
        let checksum_candidates =
            crate::accel::github_url_candidates(checksum_direct, &host.github_mirror());
        let client = crate::downloads::proxied_client_builder("FineStar/0.3")
            .connect_timeout(std::time::Duration::from_secs(20))
            .build()
            .map_err(|e| format!("初始化下载客户端失败：{e}"))?;
        let need_download = !archive.is_file();
        if need_download {
            let mut checksum_text: Option<String> = None;
            for url in &checksum_candidates {
                if let Ok(resp) = client.get(url).send().await {
                    if resp.status().is_success() {
                        if let Ok(text) = resp.text().await {
                            if text.contains(filename) {
                                checksum_text = Some(text);
                                break;
                            }
                        }
                    }
                }
            }
            let text = checksum_text.ok_or_else(|| "无法获取 FFmpeg 校验和，请检查网络后重试".to_string())?;
            let expected = text
                .lines()
                .find_map(|line| {
                    let mut parts = line.split_whitespace();
                    let hash = parts.next()?;
                    let name = parts.next().unwrap_or("");
                    if name.trim_start_matches('*') == filename {
                        Some(hash.to_ascii_lowercase())
                    } else {
                        None
                    }
                })
                .ok_or_else(|| "FFmpeg 校验和列表中没有目标文件".to_string())?;
            let part = archive.with_extension("part");
            let _ = tokio::fs::remove_file(&part).await;
            let mut last_err = String::from("没有可用的下载地址");
            let mut ok = false;
            for url in &candidates {
                let resp = match client.get(url).header("accept", "*/*").send().await {
                    Ok(r) => r,
                    Err(e) => {
                        last_err = format!("{url}：{e}");
                        continue;
                    }
                };
                if !resp.status().is_success() {
                    last_err = format!("{url}：HTTP {}", resp.status().as_u16());
                    continue;
                }
                let total = resp
                    .headers()
                    .get("content-length")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(0);
                self.set_ffmpeg_setup(EngineSetup {
                    state: "downloading".into(),
                    version: "latest".into(),
                    downloaded_bytes: 0,
                    total_bytes: total,
                    message: Some("正在下载 FFmpeg".into()),
                });
                let mut file = match tokio::fs::File::create(&part).await {
                    Ok(f) => f,
                    Err(e) => {
                        last_err = format!("无法写入 {}：{e}", part.display());
                        continue;
                    }
                };
                use futures_util::StreamExt;
                use tokio::io::AsyncWriteExt;
                let mut stream = resp.bytes_stream();
                let mut downloaded = 0u64;
                let mut stream_err: Option<String> = None;
                while let Some(chunk) = stream.next().await {
                    match chunk {
                        Ok(bytes) => {
                            if let Err(e) = file.write_all(&bytes).await {
                                stream_err = Some(format!("写入失败：{e}"));
                                break;
                            }
                            downloaded += bytes.len() as u64;
                            let current = self.ffmpeg_setup();
                            if current.downloaded_bytes == 0
                                || downloaded.saturating_sub(current.downloaded_bytes) >= 512 * 1024
                            {
                                self.set_ffmpeg_setup(EngineSetup {
                                    state: "downloading".into(),
                                    version: "latest".into(),
                                    downloaded_bytes: downloaded,
                                    total_bytes: total,
                                    message: current.message,
                                });
                            }
                        }
                        Err(e) => {
                            stream_err = Some(format!("下载中断：{e}"));
                            break;
                        }
                    }
                }
                let _ = file.flush().await;
                drop(file);
                if let Some(e) = stream_err {
                    last_err = format!("{url}：{e}");
                    let _ = tokio::fs::remove_file(&part).await;
                    continue;
                }
                if total > 0 && downloaded != total {
                    last_err = format!("{url}：下载不完整（{downloaded}/{total}）");
                    let _ = tokio::fs::remove_file(&part).await;
                    continue;
                }
                let part_for_hash = part.clone();
                let expected_owned = expected.clone();
                let hash = tokio::task::spawn_blocking(move || sha256_file(&part_for_hash)).await;
                match hash {
                    Ok(Ok(got)) if got.eq_ignore_ascii_case(&expected_owned) => {}
                    Ok(Ok(got)) => {
                        last_err = format!("SHA-256 校验失败：期望 {expected_owned}，实际 {got}");
                        let _ = tokio::fs::remove_file(&part).await;
                        continue;
                    }
                    Ok(Err(e)) => {
                        last_err = e;
                        let _ = tokio::fs::remove_file(&part).await;
                        continue;
                    }
                    Err(e) => {
                        last_err = format!("校验任务失败：{e}");
                        let _ = tokio::fs::remove_file(&part).await;
                        continue;
                    }
                }
                let _ = tokio::fs::remove_file(&archive).await;
                tokio::fs::rename(&part, &archive)
                    .await
                    .map_err(|e| format!("无法保存 FFmpeg 压缩包：{e}"))?;
                ok = true;
                break;
            }
            if !ok {
                return Err(last_err);
            }
        }
        self.set_ffmpeg_setup(EngineSetup {
            state: "extracting".into(),
            version: "latest".into(),
            downloaded_bytes: 0,
            total_bytes: 0,
            message: Some("正在解压 FFmpeg…".into()),
        });
        let extract_dir = base_dir.join("extracted");
        let _ = std::fs::remove_dir_all(&extract_dir);
        std::fs::create_dir_all(&extract_dir).map_err(|e| format!("无法创建解压目录：{e}"))?;
        let archive_clone = archive.clone();
        let extract_clone = extract_dir.clone();
        tokio::task::spawn_blocking(move || extract_archive_with(&archive_clone, &extract_clone, archive_kind))
            .await
            .map_err(|e| format!("解压任务失败：{e}"))??;
        let exe_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        let exe = find_file_recursive(&extract_dir, exe_name)
            .ok_or_else(|| "解压后未找到 ffmpeg 可执行文件".to_string())?;
        let bin_dir = exe
            .parent()
            .map(|p| p.to_path_buf())
            .ok_or_else(|| "FFmpeg 路径异常".to_string())?;
        Ok(bin_dir.to_string_lossy().into_owned())
    }

    async fn run_engine_install(self: Arc<Self>) {
        let result = self.install_engine_inner().await;
        match result {
            Ok(path) => {
                self.log("INFO", "MEDIA_ENGINE_READY", format!("path={path}"));
                if let Some(host) = self.host() {
                    if let Err(e) = host.set_media_tela_bin(path) {
                        self.log("WARN", "MEDIA_ENGINE_CONFIG_FAILED", e.clone());
                        self.set_engine_setup(EngineSetup {
                            state: "failed".into(),
                            message: Some(e),
                            ..EngineSetup::default()
                        });
                        return;
                    }
                }
                let probe = self.probe_engine().await;
                self.set_engine_setup(EngineSetup {
                    state: "done".into(),
                    message: None,
                    ..EngineSetup::default()
                });
                if !probe.available {
                    self.set_engine_setup(EngineSetup {
                        state: "failed".into(),
                        message: probe.detail.or_else(|| Some("已下载但无法启动 tela".into())),
                        ..EngineSetup::default()
                    });
                }
            }
            Err(e) => {
                self.log("WARN", "MEDIA_ENGINE_FAILED", e.clone());
                self.set_engine_setup(EngineSetup {
                    state: "failed".into(),
                    message: Some(e),
                    ..EngineSetup::default()
                });
            }
        }
    }

    async fn install_engine_inner(&self) -> Result<String, String> {
        let (filename, sha, size_hint) = engine_asset()?;
        let version = catalog::LATEST_ENGINE_VERSION;
        let host = self.host().ok_or_else(|| "服务未就绪".to_string())?;
        let base_dir = self.runtime_root().join("tela").join(version);
        std::fs::create_dir_all(&base_dir).map_err(|e| format!("无法创建引擎目录：{e}"))?;
        let archive = base_dir.join(filename);
        let direct = format!(
            "https://github.com/sfumato-ai/tela/releases/download/v{version}/{filename}"
        );
        let candidates = crate::accel::github_url_candidates(&direct, &host.github_mirror());
        let need_download = !archive.is_file()
            || tokio::task::spawn_blocking({
                let archive = archive.clone();
                let sha = sha.to_string();
                move || sha256_file(&archive).map(|s| s.eq_ignore_ascii_case(&sha)).unwrap_or(false)
            })
            .await
            .unwrap_or(false)
            == false;
        if need_download {
            let part = archive.with_extension(format!("{}.part", std::path::Path::new(filename).extension().and_then(|s| s.to_str()).unwrap_or("download")));
            let _ = tokio::fs::remove_file(&part).await;
            let client = crate::downloads::proxied_client_builder("FineStar/0.3")
                .connect_timeout(std::time::Duration::from_secs(20))
                .build()
                .map_err(|e| format!("初始化下载客户端失败：{e}"))?;
            let mut last_err = String::from("没有可用的下载地址");
            let mut ok = false;
            for url in &candidates {
                let resp = match client.get(url).header("accept", "*/*").send().await {
                    Ok(r) => r,
                    Err(e) => {
                        last_err = format!("{url}：{e}");
                        continue;
                    }
                };
                if !resp.status().is_success() {
                    last_err = format!("{url}：HTTP {}", resp.status().as_u16());
                    continue;
                }
                let total = resp
                    .headers()
                    .get("content-length")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.parse::<u64>().ok())
                    .unwrap_or(size_hint);
                self.set_engine_setup(EngineSetup {
                    state: "downloading".into(),
                    version: version.into(),
                    downloaded_bytes: 0,
                    total_bytes: total,
                    message: Some(if url.starts_with("https://github.com") {
                        "正在从 GitHub 官方下载".into()
                    } else {
                        "正在从镜像加速下载".into()
                    }),
                });
                let mut file = match tokio::fs::File::create(&part).await {
                    Ok(f) => f,
                    Err(e) => {
                        last_err = format!("无法写入 {}：{e}", part.display());
                        continue;
                    }
                };
                use futures_util::StreamExt;
                use tokio::io::AsyncWriteExt;
                let mut stream = resp.bytes_stream();
                let mut downloaded = 0u64;
                let mut stream_err: Option<String> = None;
                while let Some(chunk) = stream.next().await {
                    match chunk {
                        Ok(bytes) => {
                            if let Err(e) = file.write_all(&bytes).await {
                                stream_err = Some(format!("写入失败：{e}"));
                                break;
                            }
                            downloaded += bytes.len() as u64;
                            let current = self.engine_setup();
                            if current.downloaded_bytes == 0
                                || downloaded.saturating_sub(current.downloaded_bytes) >= 512 * 1024
                            {
                                self.set_engine_setup(EngineSetup {
                                    state: "downloading".into(),
                                    version: version.into(),
                                    downloaded_bytes: downloaded,
                                    total_bytes: total,
                                    message: current.message,
                                });
                            }
                        }
                        Err(e) => {
                            stream_err = Some(format!("下载中断：{e}"));
                            break;
                        }
                    }
                }
                let _ = file.flush().await;
                drop(file);
                if let Some(e) = stream_err {
                    last_err = format!("{url}：{e}");
                    let _ = tokio::fs::remove_file(&part).await;
                    continue;
                }
                if total > 0 && downloaded != total {
                    last_err = format!("{url}：下载不完整（{downloaded}/{total}）");
                    let _ = tokio::fs::remove_file(&part).await;
                    continue;
                }
                self.set_engine_setup(EngineSetup {
                    state: "downloading".into(),
                    version: version.into(),
                    downloaded_bytes: downloaded,
                    total_bytes: total,
                    message: Some("正在校验引擎文件…".into()),
                });
                let part_for_hash = part.clone();
                let expected = sha.to_string();
                let hash = tokio::task::spawn_blocking(move || sha256_file(&part_for_hash)).await;
                match hash {
                    Ok(Ok(got)) if got.eq_ignore_ascii_case(&expected) => {}
                    Ok(Ok(got)) => {
                        last_err = format!("SHA-256 校验失败：期望 {expected}，实际 {got}");
                        let _ = tokio::fs::remove_file(&part).await;
                        continue;
                    }
                    Ok(Err(e)) => {
                        last_err = e;
                        let _ = tokio::fs::remove_file(&part).await;
                        continue;
                    }
                    Err(e) => {
                        last_err = format!("校验任务失败：{e}");
                        let _ = tokio::fs::remove_file(&part).await;
                        continue;
                    }
                }
                let _ = tokio::fs::remove_file(&archive).await;
                tokio::fs::rename(&part, &archive)
                    .await
                    .map_err(|e| format!("无法保存引擎压缩包：{e}"))?;
                ok = true;
                break;
            }
            if !ok {
                return Err(last_err);
            }
        }
        self.set_engine_setup(EngineSetup {
            state: "extracting".into(),
            version: version.into(),
            downloaded_bytes: 0,
            total_bytes: 0,
            message: Some("正在解压引擎…".into()),
        });
        let extract_dir = base_dir.join("extracted");
        let _ = std::fs::remove_dir_all(&extract_dir);
        std::fs::create_dir_all(&extract_dir).map_err(|e| format!("无法创建解压目录：{e}"))?;
        let archive_clone = archive.clone();
        let extract_clone = extract_dir.clone();
        let extract_result = tokio::task::spawn_blocking(move || extract_archive(&archive_clone, &extract_clone))
            .await
            .map_err(|e| format!("解压任务失败：{e}"))?;
        extract_result?;
        let exe = find_tela_exe(&extract_dir).ok_or_else(|| "解压后未找到 tela 可执行文件".to_string())?;
        Ok(exe.to_string_lossy().into_owned())
    }

    pub fn preflight(&self, recipe: &MediaRecipe) -> Vec<PreflightItem> {
        let mut items: Vec<PreflightItem> = super::recipe::validate(recipe).into_iter().map(Into::into).collect();
        let (supported, detail) = platform_supported();
        if !supported {
            items.push(PreflightItem {
                level: "error",
                code: "unsupported".into(),
                message: detail,
            });
        }
        let probe = self.cached_probe();
        if !probe.available {
            items.push(PreflightItem {
                level: "error",
                code: "engine_missing".into(),
                message: probe
                    .detail
                    .clone()
                    .unwrap_or_else(|| "未找到 tela 引擎，请先在“引擎与模型”中设置路径".into()),
            });
        }
        if self.gpu.gpus().is_empty() {
            items.push(PreflightItem {
                level: "warn",
                code: "gpu_unknown".into(),
                message: "未检测到 NVIDIA 显卡信息，显存检查不可用".into(),
            });
        }
        let models_dir = self.models_dir();
        if recipe.kind == MediaKind::Upscale {
            let ok = catalog::find("relayvsr_x2")
                .map(|m| catalog::model_installed(&models_dir, m))
                .unwrap_or(false);
            if !ok {
                items.push(PreflightItem {
                    level: "error",
                    code: "model_missing".into(),
                    message: "未找到 RelayVSR X2 放大模型，请先在“引擎与模型”中下载 AI 放大套餐".into(),
                });
            }
        } else if !recipe.model_id.trim().is_empty() && !catalog::checkpoint_installed(&models_dir, recipe.model_id.trim()) {
            items.push(PreflightItem {
                level: "error",
                code: "model_missing".into(),
                message: format!(
                    "未找到模型文件：{}。请先在“引擎与模型”中下载模型",
                    recipe.model_id.trim()
                ),
            });
        }
        if recipe.vram_budget_gb.is_none() && self.settings().vram_budget_gb.is_some() {
            // Default budget is applied by the UI/server when omitted; no issue to report here.
        }
        items
    }

    pub fn submit(&self, recipe: MediaRecipe, source: &str, priority: i64) -> Result<MediaJobRow, SubmitError> {
        let issues = self.preflight(&recipe);
        if issues.iter().any(|i| i.level == "error") {
            return Err(SubmitError::Invalid(issues));
        }
        let id = new_job_id();
        let recipe_json = serde_json::to_string(&recipe).map_err(|e| SubmitError::Storage(e.to_string()))?;
        let model_id = Some(recipe.model_id.as_str()).filter(|m| !m.trim().is_empty());
        let row = self
            .store
            .insert_job(&NewJob {
                id: &id,
                kind: recipe.kind.as_str(),
                recipe_json: &recipe_json,
                model_id,
                seed: recipe.seed,
                priority,
                source,
            })
            .map_err(SubmitError::Storage)?;
        self.log("INFO", "MEDIA_JOB_QUEUED", format!("id={id} kind={} source={source}", recipe.kind.as_str()));
        self.notify.notify_one();
        Ok(row)
    }

    pub fn submit_remote(&self, recipe: MediaRecipe, source: &str) -> Result<MediaJobRow, SubmitError> {
        let s = self.settings();
        let active = self.store.count_active_remote().map_err(SubmitError::Storage)?;
        if active >= s.remote_max_queued.max(1) as i64 {
            return Err(SubmitError::Storage("remote_queue_full".into()));
        }
        self.submit(recipe, source, s.remote_priority)
    }

    pub fn cancel(&self, id: &str) -> Result<bool, String> {
        if self.store.cancel_queued(id)? {
            self.notify.notify_one();
            self.log("INFO", "MEDIA_JOB_CANCELED", format!("id={id} state=queued"));
            return Ok(true);
        }
        let flags = self.cancel_flags.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(flag) = flags.get(id) {
            flag.store(true, Ordering::Relaxed);
            self.log("INFO", "MEDIA_JOB_CANCELING", format!("id={id}"));
            return Ok(true);
        }
        Ok(false)
    }

    pub fn retry(&self, id: &str) -> Result<bool, String> {
        let ok = self.store.retry_job(id)?;
        if ok {
            self.log("INFO", "MEDIA_JOB_QUEUED", format!("id={id} retry=true"));
            self.notify.notify_one();
        }
        Ok(ok)
    }

    pub fn has_running_job(&self) -> bool {
        self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    pub fn pause_queue(&self) {
        self.queue_paused.store(true, Ordering::Relaxed);
    }

    pub fn resume_queue(&self) {
        self.queue_paused.store(false, Ordering::Relaxed);
        self.notify.notify_one();
    }

    /// Release the media GPU lease if no render is running; used before starting the LLM service.
    pub fn yield_gpu(&self) -> Result<(), String> {
        if self.running.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
            return Err("media_busy".into());
        }
        self.pause_queue();
        self.gpu.release_owner(GpuOwner::Media);
        Ok(())
    }

    pub fn delete_output(&self, id: &str) -> Result<bool, String> {
        let Some(row) = self.store.delete_output_record(id)? else {
            return Ok(false);
        };
        let managed = self.output_dir();
        let path = Path::new(&row.path);
        if path.starts_with(&managed) {
            let _ = std::fs::remove_file(path);
        }
        Ok(true)
    }

    pub fn save_asset(
        &self,
        filename: &str,
        mime: &str,
        data: &[u8],
        source: &str,
    ) -> Result<MediaAssetRow, String> {
        let safe: String = filename
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ' '))
            .collect();
        let safe = safe.trim();
        if safe.is_empty() || safe.starts_with('.') {
            return Err("invalid_filename".into());
        }
        let id = new_job_id();
        let row = MediaAssetRow {
            id: id.clone(),
            filename: safe.to_string(),
            mime: mime.to_string(),
            bytes: data.len() as i64,
            sha256: None,
            source: source.to_string(),
            created_at: now_secs(),
        };
        let data_dir = self.data_dir();
        let path = asset_path(&data_dir, &row);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("无法创建素材目录：{e}"))?;
        }
        std::fs::write(&path, data).map_err(|e| format!("无法保存素材：{e}"))?;
        self.store.insert_asset(&row)?;
        Ok(row)
    }

    pub fn resolve_submission_refs(&self, recipe: &mut MediaRecipe) -> Result<(), String> {
        let data_dir = self.data_dir();
        for r in recipe.refs.iter_mut() {
            if let Some(path) = &r.path {
                if !path.trim().is_empty() {
                    continue;
                }
            }
            let Some(asset_id) = r.asset_id.clone() else {
                continue;
            };
            let Some(asset) = self.store.get_asset(&asset_id)? else {
                return Err("invalid_ref".into());
            };
            if !asset_path(&data_dir, &asset).is_file() {
                return Err("invalid_ref".into());
            }
            r.path = Some(asset_path(&data_dir, &asset).to_string_lossy().into_owned());
        }
        Ok(())
    }

    pub fn start_worker(self: &Arc<Self>) {
        if self.worker_started.swap(true, Ordering::SeqCst) {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            me.worker_loop().await;
        });
    }

    async fn worker_loop(self: Arc<Self>) {
        loop {
            if self.queue_paused.load(Ordering::Relaxed) {
                tokio::select! {
                    _ = self.notify.notified() => {}
                    _ = tokio::time::sleep(std::time::Duration::from_millis(800)) => {}
                }
                continue;
            }
            let next = match self.store.next_queued() {
                Ok(j) => j,
                Err(_) => None,
            };
            let Some(job) = next else {
                tokio::select! {
                    _ = self.notify.notified() => {}
                    _ = tokio::time::sleep(std::time::Duration::from_millis(800)) => {}
                }
                continue;
            };
            self.process_next(job).await;
        }
    }

    async fn process_next(self: &Arc<Self>, job: MediaJobRow) {
        let Some(host) = self.host() else {
            tokio::time::sleep(std::time::Duration::from_millis(800)).await;
            return;
        };
        let settings = host.media_settings();
        let device = settings.media_device();
        match self.gpu.request(GpuOwner::Media, device, format!("创作任务 {}", short_id(&job.id))) {
            LeaseResult::Busy { holder } => {
                let llm = host.llm_status();
                let reason = if holder.owner == GpuOwner::Llm && llm.busy {
                    "gpu_llm_busy"
                } else {
                    "gpu_llm_idle"
                };
                if settings.auto_yield && holder.owner == GpuOwner::Llm && !llm.busy {
                    host.stop_llm().await;
                    self.gpu.release_owner(GpuOwner::Llm);
                    self.notify.notify_one();
                    return;
                }
                let _ = self.store.set_phase(&job.id, "queued", "waiting_gpu", Some(reason));
                self.log("INFO", "GPU_LEASE_DENIED", format!("job={} holder={:?}", job.id, holder.owner));
                tokio::select! {
                    _ = self.notify.notified() => {}
                    _ = tokio::time::sleep(std::time::Duration::from_millis(1000)) => {}
                }
                return;
            }
            LeaseResult::Granted(_) => {}
        }

        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel_flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(job.id.clone(), cancel.clone());
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = Some(RunningJob {
            id: job.id.clone(),
            cancel: cancel.clone(),
        });

        // Re-check the job in case it was canceled between selection and lease.
        let current = self.store.get_job(&job.id).ok().flatten();
        if current.as_ref().map(|j| j.status.as_str()) != Some("queued") {
            self.finish_guards(&job.id);
            return;
        }

        let recipe: MediaRecipe = match serde_json::from_str(&job.recipe_json) {
            Ok(r) => r,
            Err(e) => {
                let _ = self.store.finish_job(
                    &job.id,
                    "failed",
                    None,
                    Some("invalid_recipe"),
                    Some(&format!("配方解析失败：{e}")),
                    None,
                );
                self.finish_guards(&job.id);
                return;
            }
        };

        let data_dir = host.data_dir();
        let tmp_dir = data_dir.join("media").join("tmp").join(&job.id);
        if let Err(e) = std::fs::create_dir_all(&tmp_dir) {
            let _ = self.store.finish_job(&job.id, "failed", None, Some("io"), Some(&e.to_string()), None);
            self.finish_guards(&job.id);
            return;
        }
        let resolved_refs: Vec<Option<String>> = recipe.refs.iter().map(|r| r.path.clone()).collect();
        let source_path = recipe
            .refs
            .iter()
            .find(|r| matches!(r.role, super::recipe::RefRole::Image | super::recipe::RefRole::Video))
            .and_then(|r| r.path.clone());
        let ext = compiler::output_ext(&recipe, source_path.as_deref());
        let tmp_output = tmp_dir.join(format!("{}.{}", job.id, ext));
        let output_path_str = tmp_output.to_string_lossy().into_owned();

        let prompt = recipe.prompt.clone();
        let prompt_arg = if prompt.chars().count() > 3000 {
            let p = tmp_dir.join("prompt.txt");
            if let Err(e) = std::fs::write(&p, &prompt) {
                let _ = self.store.finish_job(&job.id, "failed", None, Some("io"), Some(&e.to_string()), None);
                self.finish_guards(&job.id);
                return;
            }
            format!("@{}", p.to_string_lossy())
        } else {
            prompt
        };

        let compiled = match compiler::compile(
            &recipe,
            &CompileCtx {
                prompt_arg: &prompt_arg,
                output_path: &output_path_str,
                source_path: source_path.as_deref(),
                resolved_refs: &resolved_refs,
            },
        ) {
            Ok(c) => c,
            Err(issues) => {
                let detail = issues.iter().map(|i| i.message.clone()).collect::<Vec<_>>().join("；");
                let _ = self.store.finish_job(&job.id, "failed", None, Some("invalid_recipe"), Some(&detail), None);
                self.log("WARN", "MEDIA_JOB_FAILED", format!("id={} code=invalid_recipe", job.id));
                self.finish_guards(&job.id);
                let _ = std::fs::remove_dir_all(&tmp_dir);
                return;
            }
        };

        let Some(bin) = tela::resolve_bin(&settings.tela_bin) else {
            let _ = self.store.finish_job(
                &job.id,
                "failed",
                None,
                Some("engine_missing"),
                Some("未找到 tela 可执行文件"),
                None,
            );
            self.finish_guards(&job.id);
            let _ = std::fs::remove_dir_all(&tmp_dir);
            return;
        };

        let argv_json = serde_json::to_string(&compiled.argv).unwrap_or_default();
        let _ = self.store.mark_started(&job.id, &argv_json, self.cached_probe().version.as_deref());
        self.log("INFO", "MEDIA_JOB_STARTED", format!("id={} kind={}", job.id, job.kind));

        let log_path = data_dir.join("logs").join("media").join(format!("{}.log", job.id));
        let store = self.store.clone();
        let id_for_progress = job.id.clone();
        let outcome = tela::run_render(
            RenderRequest {
                bin: &bin,
                argv: &compiled.argv,
                models_dir: &self.models_dir(),
                ffmpeg_dir: &self.effective_ffmpeg_dir(),
                log_path: &log_path,
                cancel: cancel.clone(),
            },
            move |p, phase| {
                let _ = store.set_progress(&id_for_progress, Some(p), phase);
            },
        )
        .await;

        let date_dir = self.output_dir().join(today_dir());
        if outcome.success && tmp_output.is_file() {
            let _ = std::fs::create_dir_all(&date_dir);
            let final_path = date_dir.join(format!("{}.{}", job.id, ext));
            let moved = std::fs::rename(&tmp_output, &final_path).or_else(|_| {
                std::fs::copy(&tmp_output, &final_path).map(|_| ()).and_then(|_| std::fs::remove_file(&tmp_output))
            });
            match moved {
                Ok(()) => {
                    let kind = if compiled.expects_video { "video" } else { "image" };
                    let bytes = std::fs::metadata(&final_path).ok().map(|m| m.len() as i64);
                    let out_id = new_job_id();
                    let output_row = MediaOutputRow {
                        id: out_id.clone(),
                        job_id: job.id.clone(),
                        kind: kind.into(),
                        path: final_path.to_string_lossy().into_owned(),
                        thumb_path: None,
                        bytes,
                        width: None,
                        height: None,
                        duration_ms: None,
                        starred: false,
                        created_at: now_secs(),
                    };
                    let _ = self.store.insert_output(&output_row);
                    let meta = serde_json::json!({
                        "schema": 1,
                        "job_id": job.id,
                        "recipe": recipe,
                        "argv": compiled.argv,
                        "engine_version": self.cached_probe().version,
                        "finished_at": now_secs(),
                    });
                    let _ = std::fs::write(
                        date_dir.join(format!("{}.meta.json", job.id)),
                        serde_json::to_string_pretty(&meta).unwrap_or_default(),
                    );
                    let final_str = final_path.to_string_lossy().into_owned();
                    let _ = self
                        .store
                        .finish_job(&job.id, "succeeded", outcome.exit_code, None, None, Some(&final_str));
                    self.log("INFO", "MEDIA_OUTPUT_SAVED", format!("job={} id={}", job.id, out_id));
                    self.log("INFO", "MEDIA_JOB_FINISHED", format!("id={}", job.id));
                }
                Err(e) => {
                    let _ = self
                        .store
                        .finish_job(&job.id, "failed", outcome.exit_code, Some("io"), Some(&format!("无法保存输出：{e}")), None);
                    self.log("WARN", "MEDIA_JOB_FAILED", format!("id={} code=io", job.id));
                }
            }
        } else if outcome.canceled {
            let _ = self.store.finish_job(&job.id, "canceled", outcome.exit_code, Some("canceled"), None, None);
            self.log("INFO", "MEDIA_JOB_CANCELED", format!("id={}", job.id));
        } else {
            let detail = if outcome.tail.trim().is_empty() {
                format!("tela 退出码 {:?}", outcome.exit_code)
            } else {
                outcome.tail.chars().take(800).collect()
            };
            let _ = self
                .store
                .finish_job(&job.id, "failed", outcome.exit_code, Some("render_failed"), Some(&detail), None);
            self.log("WARN", "MEDIA_JOB_FAILED", format!("id={} code=render_failed", job.id));
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
        self.finish_guards(&job.id);
        let _ = date_dir;
    }

    fn finish_guards(&self, id: &str) {
        self.cancel_flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id);
        let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
        if running.as_ref().map(|r| r.id.as_str()) == Some(id) {
            *running = None;
        }
        drop(running);
        self.gpu.release_owner(GpuOwner::Media);
        self.notify.notify_one();
    }

    pub async fn shutdown(&self) {
        let flags: Vec<Arc<AtomicBool>> = self
            .cancel_flags
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        for flag in flags {
            flag.store(true, Ordering::Relaxed);
        }
        self.gpu.release_owner(GpuOwner::Media);
    }
}

fn ffmpeg_asset() -> Result<(&'static str, &'static str), String> {
    if cfg!(target_os = "windows") {
        Ok(("ffmpeg-master-latest-win64-gpl.zip", "zip"))
    } else if cfg!(target_os = "linux") {
        Ok(("ffmpeg-master-latest-linux64-gpl.tar.xz", "tar"))
    } else {
        Err("当前系统不支持安装 FFmpeg".into())
    }
}

fn find_file_recursive(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().and_then(|n| n.to_str()) == Some(name) {
                return Some(path);
            }
        }
    }
    None
}

fn extract_archive_with(archive: &Path, dest: &Path, kind: &str) -> Result<(), String> {
    let mut cmd = std::process::Command::new("tar");
    if kind == "tar" {
        cmd.arg("-xJf");
    } else {
        cmd.arg("-xf");
    }
    cmd.arg(archive).arg("-C").arg(dest);
    crate::process::std_no_window(&mut cmd);
    let status = cmd.status();
    if let Ok(s) = status {
        if s.success() {
            return Ok(());
        }
    }
    #[cfg(windows)]
    if kind == "zip" {
        let ps = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            archive.display().to_string().replace("'", "''"),
            dest.display().to_string().replace("'", "''")
        );
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", &ps]);
        crate::process::std_no_window(&mut cmd);
        let out = cmd.output();
        if let Ok(o) = out {
            if o.status.success() {
                return Ok(());
            }
            return Err(format!("解压失败：{}", String::from_utf8_lossy(&o.stderr)));
        }
    }
    Err(format!("解压失败：无法解压 {}", archive.display()))
}

fn engine_asset() -> Result<(&'static str, &'static str, u64), String> {
    if cfg!(target_os = "windows") {
        Ok((
            "tela-windows-x86_64-cu128.zip",
            "d3484530f6e35c2ceb823e038dd98d5b43aadb5c77b068a321f90b4afaf5d292",
            607_675_862,
        ))
    } else if cfg!(target_os = "linux") {
        Ok((
            "tela-linux-x86_64-cu128.tar.gz",
            "5a637c0274550dbd05b4815f882a1ee868700a0629ec0570342f71ca720c411b",
            0,
        ))
    } else {
        Err("当前系统不支持安装 tela 引擎".into())
    }
}

fn sha256_file(path: &Path) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| format!("无法读取文件：{e}"))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("读取文件失败：{e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

fn extract_archive(archive: &Path, dest: &Path) -> Result<(), String> {
    let mut cmd = std::process::Command::new("tar");
    cmd.arg("-xf").arg(archive).arg("-C").arg(dest);
    crate::process::std_no_window(&mut cmd);
    let status = cmd.status();
    if let Ok(s) = status {
        if s.success() {
            return Ok(());
        }
    }
    #[cfg(windows)]
    {
        let ps = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            archive.display().to_string().replace("'", "''"),
            dest.display().to_string().replace("'", "''")
        );
        let mut cmd = std::process::Command::new("powershell");
        cmd.args(["-NoProfile", "-Command", &ps]);
        crate::process::std_no_window(&mut cmd);
        let out = cmd.output();
        if let Ok(o) = out {
            if o.status.success() {
                return Ok(());
            }
            return Err(format!("解压失败：{}", String::from_utf8_lossy(&o.stderr)));
        }
    }
    Err(format!("解压失败：无法解压 {}", archive.display()))
}

fn find_tela_exe(dir: &Path) -> Option<PathBuf> {
    let target = if cfg!(windows) { "tela.exe" } else { "tela" };
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().and_then(|n| n.to_str()) == Some(target) {
                return Some(path);
            }
        }
    }
    None
}

fn short_id(id: &str) -> &str {
    &id[..id.len().min(8)]
}

pub fn recipe_kind_label(kind: MediaKind) -> &'static str {
    kind.as_str()
}
