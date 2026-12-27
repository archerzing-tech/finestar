//! Model download manager.
//!
//! One active download at a time, HTTP Range resume via a `.part` file,
//! mirror fallback across candidate URLs, pause/resume/cancel and a small
//! persisted job list (`downloads.json` in the app data directory).

use crate::catalog::{self, CatalogModel};
use crate::strata_catalog::StrataModel;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncSeekExt, AsyncWriteExt, BufReader, SeekFrom};
use tokio::task::JoinSet;

const FLAG_NONE: u8 = 0;
const FLAG_PAUSE: u8 = 1;
const FLAG_CANCEL: u8 = 2;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DownloadState {
    Queued,
    Downloading,
    Paused,
    Verifying,
    Installing,
    Ready,
    Failed,
    Cancelled,
}

impl DownloadState {
    pub fn is_active(&self) -> bool {
        matches!(
            self,
            DownloadState::Queued
                | DownloadState::Downloading
                | DownloadState::Verifying
                | DownloadState::Installing
        )
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadJob {
    pub id: String,
    pub display_name: String,
    pub file_name: String,
    pub dest_path: String,
    pub state: DownloadState,
    pub total_bytes: u64,
    pub downloaded_bytes: u64,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
    pub error: Option<String>,
    pub started_at: i64,
    pub updated_at: i64,
    /// Empty for built-in single-file GGUF downloads; `strata` for jobs run by
    /// the Strata installer.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    /// Download labels seen by a Strata job, used to remove resumable `.part`
    /// files when the user cancels.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
}

struct Inner {
    state_path: PathBuf,
    data: Mutex<HashMap<String, DownloadJob>>,
    active: Mutex<HashMap<String, Arc<AtomicU8>>>,
    proxy: Mutex<String>,
    concurrency: Mutex<u32>,
    segments: Mutex<u32>,
}

pub fn apply_proxy(builder: reqwest::ClientBuilder, proxy: &str) -> reqwest::ClientBuilder {
    let p = proxy.trim();
    if p.eq_ignore_ascii_case("direct") {
        builder.no_proxy()
    } else if p.is_empty() || p.eq_ignore_ascii_case("system") {
        builder
    } else {
        match reqwest::Proxy::all(p) {
            Ok(pr) => builder.proxy(pr),
            Err(_) => builder,
        }
    }
}

/// Process-wide download proxy shared by engine installers and the updater.
static ACTIVE_PROXY: Mutex<Option<String>> = Mutex::new(None);

pub fn set_active_proxy(proxy: &str) {
    *ACTIVE_PROXY.lock().unwrap_or_else(|e| e.into_inner()) = Some(proxy.trim().to_string());
}

pub fn active_proxy() -> String {
    ACTIVE_PROXY
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| "system".into())
}

/// Reqwest client builder that applies the configured download proxy.
pub fn proxied_client_builder(user_agent: &str) -> reqwest::ClientBuilder {
    apply_proxy(reqwest::Client::builder().user_agent(user_agent), &active_proxy())
}

/// Child-process proxy environment variables (empty for system proxy).
pub fn proxy_env_vars() -> Vec<(String, String)> {
    let proxy = active_proxy();
    let p = proxy.trim();
    if p.eq_ignore_ascii_case("direct") {
        return vec![
            ("NO_PROXY".into(), "*".into()),
            ("no_proxy".into(), "*".into()),
        ];
    }
    if p.is_empty() || p.eq_ignore_ascii_case("system") {
        return Vec::new();
    }
    vec![
        ("HTTP_PROXY".into(), p.to_string()),
        ("HTTPS_PROXY".into(), p.to_string()),
        ("ALL_PROXY".into(), p.to_string()),
        ("http_proxy".into(), p.to_string()),
        ("https_proxy".into(), p.to_string()),
        ("all_proxy".into(), p.to_string()),
    ]
}

/// Apply the configured proxy to a tokio child process.
pub fn apply_proxy_env(cmd: &mut tokio::process::Command) {
    for (k, v) in proxy_env_vars() {
        cmd.env(k, v);
    }
}

#[derive(Clone)]
pub struct DownloadManager {
    inner: Arc<Inner>,
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn part_path(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

fn tail_chars(text: &str, max: usize) -> String {
    let count = text.chars().count();
    text.chars().skip(count.saturating_sub(max)).collect()
}

fn remove_part_files(dir: &Path) {
    if !dir.is_dir() {
        return;
    }
    fn walk(dir: &Path, depth: usize) {
        if depth > 6 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, depth + 1);
            } else {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.ends_with(".part")
                    || name.ends_with(".part.chunks")
                    || name.ends_with(".part.src")
                {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
    walk(dir, 0);
    let _ = std::fs::remove_dir(dir);
}

async fn stop_strata_process(child: &mut tokio::process::Child) {
    #[cfg(windows)]
    if let Some(pid) = child.id() {
        let mut cmd = std::process::Command::new("taskkill");
        cmd.args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        crate::process::std_no_window(&mut cmd);
        let _ = cmd.status();
    }
    #[cfg(not(windows))]
    if let Some(pid) = child.id() {
        let _ = std::process::Command::new("kill")
            .args(["-9", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill().await;
    let _ = child.wait().await;
}

fn remove_strata_partials(root: &Path, labels: &[String]) {
    if labels.is_empty() || !root.is_dir() {
        return;
    }
    let wanted: HashSet<String> = labels
        .iter()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .flat_map(|l| {
            [
                format!("{l}.part"),
                format!("{l}.part.chunks"),
                format!("{l}.part.src"),
            ]
        })
        .collect();
    fn walk(dir: &Path, wanted: &HashSet<String>, depth: usize) {
        if depth > 6 {
            return;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, wanted, depth + 1);
            } else {
                let name = entry.file_name().to_string_lossy().into_owned();
                if wanted.contains(&name) {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
    walk(root, &wanted, 0);
}

fn find_setup_root(path: &Path) -> Option<PathBuf> {
    let mut cur = if path.is_dir() {
        Some(path.to_path_buf())
    } else {
        path.parent().map(Path::to_path_buf)
    };
    while let Some(dir) = cur {
        if dir.join("setup.py").is_file() {
            return Some(dir);
        }
        cur = dir.parent().map(Path::to_path_buf);
    }
    None
}

pub(crate) fn find_strata_root(strata_bin: &str) -> Option<PathBuf> {
    let resolved = crate::providers::strata::resolve_bin(strata_bin.trim());
    let bin = resolved.trim();
    if !bin.is_empty() && (bin.contains('/') || bin.contains('\\')) {
        if let Some(root) = find_setup_root(Path::new(bin)) {
            return Some(root);
        }
    }
    if let Some(data) = crate::models::strata_data_dir() {
        let base = data.join("terminal");
        let current = base.join("current");
        if current.join("setup.py").is_file() {
            return Some(current);
        }
        if let Ok(entries) = std::fs::read_dir(&base) {
            let mut versions: Vec<(String, PathBuf)> = entries
                .flatten()
                .filter_map(|entry| {
                    let path = entry.path();
                    if path.join("setup.py").is_file() {
                        Some((entry.file_name().to_string_lossy().into_owned(), path))
                    } else {
                        None
                    }
                })
                .collect();
            versions.sort_by(|a, b| a.0.cmp(&b.0));
            if let Some((_, path)) = versions.pop() {
                return Some(path);
            }
        }
    }
    None
}

pub(crate) fn find_strata_python(root: &Path) -> Option<String> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        candidates.push(root.join("python").join("python.exe"));
        candidates.push(root.join(".venv").join("Scripts").join("python.exe"));
    } else {
        candidates.push(root.join("python").join("bin").join("python3"));
        candidates.push(root.join("python").join("bin").join("python"));
        candidates.push(root.join(".venv").join("bin").join("python"));
    }
    if let Some(path) = candidates.into_iter().find(|p| p.is_file()) {
        return Some(path.to_string_lossy().into_owned());
    }
    for name in ["python3", "python"] {
        let ok = std::process::Command::new(name)
            .arg("--version")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            return Some(name.to_string());
        }
    }
    None
}

fn strata_launcher_command(program: &str, args: &[String]) -> tokio::process::Command {
    let lower = program.to_ascii_lowercase();
    let mut cmd = if cfg!(windows) && (lower.ends_with(".cmd") || lower.ends_with(".bat")) {
        let mut c = tokio::process::Command::new("cmd.exe");
        c.arg("/C").arg(program).arg("install").arg("--");
        c
    } else {
        let mut c = tokio::process::Command::new(program);
        c.arg("install").arg("--");
        c
    };
    cmd.args(args);
    cmd
}

fn build_strata_installer(
    strata_bin: &str,
    model: &StrataModel,
    models_dir: &Path,
    hf_endpoint: &str,
) -> Result<tokio::process::Command, String> {
    let args: Vec<String> = vec![
        "--family".into(),
        model.family.clone(),
        "--model".into(),
        model.model.clone(),
        "--data-dir".into(),
        models_dir.to_string_lossy().into_owned(),
        "--yes".into(),
        "--no-start".into(),
        "--output".into(),
        "jsonl".into(),
    ];
    let mut cmd = if let Some(root) = find_strata_root(strata_bin) {
        let setup = root.join("setup.py");
        if setup.is_file() {
            if let Some(python) = find_strata_python(&root) {
                let strata_py = root.join("strata.py");
                let mut c = tokio::process::Command::new(python);
                if strata_py.is_file() {
                    // Use the same entry point as `strata install -- ...` so the
                    // Terminal bundle sets its own installer environment.
                    c.arg(&strata_py).arg("install").arg("--").args(&args).current_dir(&root);
                } else {
                    c.arg(&setup).arg("--setup").args(&args).current_dir(&root);
                    if root.join("python").is_dir() && root.join("VERSION").is_file() {
                        c.env("STRATA_CONTROL_INSTALL", "1");
                        c.env("STRATA_INSTALL_DIR", &root);
                    }
                }
                c.env("PYTHONUTF8", "1")
                    .env("PYTHONNOUSERSITE", "1")
                    .env_remove("PYTHONHOME")
                    .env_remove("PYTHONPATH");
                c
            } else {
                let launcher = if cfg!(windows) {
                    root.join("bin").join("strata.cmd")
                } else {
                    root.join("bin").join("strata")
                };
                strata_launcher_command(&launcher.to_string_lossy(), &args)
            }
        } else {
            return Err(format!("Strata 安装不完整：缺少 {}", setup.display()));
        }
    } else if !strata_bin.trim().is_empty() {
        let resolved = crate::providers::strata::resolve_bin(strata_bin.trim());
        strata_launcher_command(&resolved, &args)
    } else {
        return Err("未找到 Strata 安装，请先在「设置」中安装 Strata 引擎".into());
    };
    if let Some(endpoint) = crate::accel::effective_hf_endpoint(hf_endpoint) {
        cmd.env("HF_ENDPOINT", endpoint);
    }
    // Strata's installer is a Python program; make it emit UTF-8 on every OS so
    // progress/error lines are not garbled under the Windows legacy code page.
    cmd.env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8");
    cmd.stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    crate::process::tokio_no_window(&mut cmd);
    Ok(cmd)
}

struct StrataRunState {
    files: Vec<String>,
    labels: HashMap<String, (u64, u64)>,
    last_tick: Instant,
    last_done: u64,
    speed: f64,
    json_error: Option<String>,
    done_exit: Option<i64>,
    saw_progress: bool,
    last_stderr: String,
}

fn apply_strata_event(inner: &Arc<Inner>, id: &str, line: &str, state: &mut StrataRunState) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(line.trim()) else {
        return;
    };
    let event = value.get("event").and_then(|v| v.as_str()).unwrap_or("");
    match event {
        "step" => {
            let title = value
                .get("title")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let lower = title.to_ascii_lowercase();
            let downloading = lower.contains("download") || title.contains("下载");
            let phase = if downloading || !state.saw_progress {
                DownloadState::Downloading
            } else {
                DownloadState::Installing
            };
            set_job(inner, id, false, |j| {
                j.state = phase;
                if !title.is_empty() {
                    j.file_name = title;
                }
            });
        }
        "progress" => {
            let label = value
                .get("label")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if label.is_empty() {
                return;
            }
            let done = value.get("done_bytes").and_then(|v| v.as_u64()).unwrap_or(0);
            let total = value.get("total_bytes").and_then(|v| v.as_u64()).unwrap_or(0);
            let lower = label.to_ascii_lowercase();
            if lower.starts_with("checking ") || lower.starts_with("verifying ") {
                set_job(inner, id, false, |j| {
                    j.state = DownloadState::Verifying;
                    j.file_name = label.clone();
                    j.downloaded_bytes = done;
                    j.total_bytes = total.max(done);
                    j.speed_bps = 0;
                    j.eta_secs = None;
                });
                return;
            }
            state.saw_progress = true;
            let is_new_label = !state.labels.contains_key(&label);
            state.labels.insert(label.clone(), (done, total));
            let files_changed = if !state.files.contains(&label) {
                state.files.push(label.clone());
                true
            } else {
                false
            };
            let agg_done: u64 = state.labels.values().map(|(d, _)| *d).sum();
            let agg_total: u64 = state.labels.values().map(|(_, t)| *t).sum();
            let elapsed = state.last_tick.elapsed().as_secs_f64();
            if elapsed >= 0.25 {
                let instant = agg_done.saturating_sub(state.last_done) as f64 / elapsed;
                state.speed = if state.speed <= 0.0 {
                    instant
                } else {
                    state.speed * 0.55 + instant * 0.45
                };
                state.last_tick = Instant::now();
                state.last_done = agg_done;
            }
            let eta = if state.speed > 1024.0 && agg_total > agg_done {
                Some(((agg_total - agg_done) as f64 / state.speed) as u64)
            } else {
                None
            };
            let speed_bps = state.speed.round() as u64;
            let files = state.files.clone();
            set_job(inner, id, is_new_label || files_changed, |j| {
                j.state = DownloadState::Downloading;
                j.file_name = label.clone();
                j.total_bytes = agg_total.max(agg_done);
                j.downloaded_bytes = agg_done;
                j.speed_bps = speed_bps;
                j.eta_secs = eta;
                j.error = None;
                j.files = files;
            });
        }
        "error" => {
            let message = value
                .get("message")
                .and_then(|v| v.as_str())
                .unwrap_or("Strata 安装失败")
                .to_string();
            let hint = value.get("hint").and_then(|v| v.as_str()).unwrap_or("").trim();
            state.json_error = Some(if hint.is_empty() {
                message
            } else {
                format!("{message}（{hint}）")
            });
        }
        "done" => {
            if let Some(code) = value.get("exit_code").and_then(|v| v.as_i64()) {
                state.done_exit = Some(code);
            }
        }
        _ => {}
    }
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

fn persist_inner(inner: &Inner) {
    let snapshot: HashMap<String, DownloadJob> =
        inner.data.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let Ok(json) = serde_json::to_vec_pretty(&snapshot) else {
        return;
    };
    if let Some(parent) = inner.state_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let tmp = inner.state_path.with_extension("json.tmp");
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, &inner.state_path);
    }
}

fn set_job<F: FnOnce(&mut DownloadJob)>(inner: &Inner, id: &str, persist: bool, f: F) {
    let mut map = inner.data.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(job) = map.get_mut(id) {
        f(job);
        job.updated_at = now_secs();
    }
    drop(map);
    if persist {
        persist_inner(inner);
    }
}

impl DownloadManager {
    pub fn new(data_dir: &Path) -> Self {
        let state_path = data_dir.join("downloads.json");
        let mut map: HashMap<String, DownloadJob> = std::fs::read(&state_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        for job in map.values_mut() {
            if job.state.is_active() {
                job.state = DownloadState::Paused;
                job.speed_bps = 0;
                job.eta_secs = None;
            }
            if matches!(job.state, DownloadState::Paused | DownloadState::Failed) {
                let dest = PathBuf::from(&job.dest_path);
                let len = file_len(&dest);
                if dest.is_file() && len > 0 && (job.total_bytes == 0 || job.total_bytes == len) {
                    job.state = DownloadState::Ready;
                    job.downloaded_bytes = len;
                    job.total_bytes = len;
                }
            }
        }
        Self {
            inner: Arc::new(Inner {
                state_path,
                data: Mutex::new(map),
                active: Mutex::new(HashMap::new()),
                proxy: Mutex::new("system".into()),
                concurrency: Mutex::new(1),
                segments: Mutex::new(8),
            }),
        }
    }

    pub fn configure(&self, proxy: &str, concurrency: u32, segments: u32) {
        set_active_proxy(proxy);
        *self.inner.proxy.lock().unwrap_or_else(|e| e.into_inner()) = proxy.trim().to_string();
        *self.inner.concurrency.lock().unwrap_or_else(|e| e.into_inner()) = concurrency.clamp(1, 8);
        *self.inner.segments.lock().unwrap_or_else(|e| e.into_inner()) = segments.clamp(1, 16);
    }

    fn concurrency(&self) -> usize {
        *self.inner.concurrency.lock().unwrap_or_else(|e| e.into_inner()) as usize
    }

    fn active_count(&self) -> usize {
        self.inner.active.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    /// Mark an already complete file as ready and return its job.
    pub fn mark_ready(&self, model: &CatalogModel, dest: &Path) -> DownloadJob {
        let len = file_len(dest);
        let now = now_secs();
        let mut map = self.inner.data.lock().unwrap_or_else(|e| e.into_inner());
        let job = map.entry(model.id.clone()).or_insert_with(|| DownloadJob {
            id: model.id.clone(),
            display_name: model.display_name.clone(),
            file_name: model.file_name.clone(),
            dest_path: display_path(dest),
            state: DownloadState::Ready,
            total_bytes: len,
            downloaded_bytes: len,
            speed_bps: 0,
            eta_secs: None,
            error: None,
            started_at: now,
            updated_at: now,
            kind: String::new(),
            files: Vec::new(),
        });
        job.state = DownloadState::Ready;
        job.total_bytes = len;
        job.downloaded_bytes = len;
        job.speed_bps = 0;
        job.eta_secs = None;
        job.error = None;
        job.dest_path = display_path(dest);
        job.updated_at = now;
        let out = job.clone();
        drop(map);
        persist_inner(&self.inner);
        out
    }

    fn slot_error(&self) -> String {
        format!(
            "已有 {} 个下载任务在运行（并发上限），请等待完成或调整并发设置",
            self.concurrency()
        )
    }

    pub fn jobs(&self) -> Vec<DownloadJob> {
        let mut jobs: Vec<DownloadJob> = self
            .inner
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        jobs.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
        jobs
    }

    pub fn job(&self, id: &str) -> Option<DownloadJob> {
        self.inner
            .data
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(id)
            .cloned()
    }

    /// Start (or resume) downloading a catalog model into `models_dir`.
    pub fn start(&self, model: &CatalogModel, models_dir: &Path, hf_endpoint: &str) -> Result<DownloadJob, String> {
        let dir = models_dir.join(catalog::dir_name(model));
        let dest = dir.join(&model.file_name);

        if dest.is_file() && file_len(&dest) > 0 {
            return Ok(self.mark_ready(model, &dest));
        }
        if self.active_count() >= self.concurrency() {
            return Err(self.slot_error());
        }

        std::fs::create_dir_all(&dir).map_err(|e| format!("无法创建模型目录 {}：{e}", dir.display()))?;
        let part = part_path(&dest);
        let downloaded = file_len(&part);
        let now = now_secs();
        let job = DownloadJob {
            id: model.id.clone(),
            display_name: model.display_name.clone(),
            file_name: model.file_name.clone(),
            dest_path: display_path(&dest),
            state: DownloadState::Queued,
            total_bytes: if model.size_bytes > 0 { model.size_bytes } else { downloaded },
            downloaded_bytes: downloaded,
            speed_bps: 0,
            eta_secs: None,
            error: None,
            started_at: now,
            updated_at: now,
            kind: String::new(),
            files: Vec::new(),
        };
        {
            let mut map = self.inner.data.lock().unwrap_or_else(|e| e.into_inner());
            map.insert(model.id.clone(), job.clone());
        }
        persist_inner(&self.inner);

        let urls = catalog::download_urls(model, hf_endpoint);
        self.spawn_job(model.clone(), dest, urls);
        Ok(job)
    }

    /// Start a media model download (catalog file with pinned SHA-256).
    pub fn start_media(
        &self,
        model: &crate::media::catalog::MediaModel,
        models_dir: &Path,
        hf_endpoint: &str,
    ) -> Result<DownloadJob, String> {
        let dest = crate::media::catalog::model_path(models_dir, model);
        let id = crate::media::catalog::download_id(model.id);
        if dest.is_file() {
            let len = file_len(&dest);
            if len == model.size_bytes {
                let synth = media_catalog_model(model, &id);
                return Ok(self.mark_ready(&synth, &dest));
            }
        }
        if self.active_count() >= self.concurrency() {
            return Err(self.slot_error());
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("无法创建模型目录 {}：{e}", parent.display()))?;
        }
        let part = part_path(&dest);
        let downloaded = file_len(&part);
        let now = now_secs();
        let job = DownloadJob {
            id: id.clone(),
            display_name: model.display_name.to_string(),
            file_name: model.filename.to_string(),
            dest_path: display_path(&dest),
            state: DownloadState::Queued,
            total_bytes: model.size_bytes,
            downloaded_bytes: downloaded,
            speed_bps: 0,
            eta_secs: None,
            error: None,
            started_at: now,
            updated_at: now,
            kind: "media_model".into(),
            files: Vec::new(),
        };
        {
            let mut map = self.inner.data.lock().unwrap_or_else(|e| e.into_inner());
            map.insert(id.clone(), job.clone());
        }
        persist_inner(&self.inner);
        let synth = media_catalog_model(model, &id);
        let urls = crate::media::catalog::download_urls(model, hf_endpoint);
        self.spawn_job(synth, dest, urls);
        Ok(job)
    }

    fn spawn_job(&self, model: CatalogModel, dest: PathBuf, urls: Vec<String>) {
        if let Some(parent) = dest.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        {
            let mut map = self.inner.data.lock().unwrap_or_else(|e| e.into_inner());
            map.entry(model.id.clone()).or_insert_with(|| {
                let now = now_secs();
                DownloadJob {
                    id: model.id.clone(),
                    display_name: model.display_name.clone(),
                    file_name: model.file_name.clone(),
                    dest_path: display_path(&dest),
                    state: DownloadState::Queued,
                    total_bytes: model.size_bytes,
                    downloaded_bytes: 0,
                    speed_bps: 0,
                    eta_secs: None,
                    error: None,
                    started_at: now,
                    updated_at: now,
                    kind: String::new(),
                    files: Vec::new(),
                }
            });
        }
        let flag = Arc::new(AtomicU8::new(FLAG_NONE));
        {
            let mut active = self.inner.active.lock().unwrap_or_else(|e| e.into_inner());
            active.insert(model.id.clone(), flag.clone());
        }
        let inner = self.inner.clone();
        let id = model.id.clone();
        let flag_for_clear = flag.clone();
        tokio::spawn(async move {
            run_job(&inner, &model, &dest, &urls, &flag).await;
            let mut active = inner.active.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(current) = active.get(&id) {
                if Arc::ptr_eq(current, &flag_for_clear) {
                    active.remove(&id);
                }
            }
        });
    }

    /// Start (or resume) downloading a Strata-optimized model by running the
    /// installed Strata installer with `--no-start --output jsonl`.
    pub fn start_strata(
        &self,
        model: &StrataModel,
        models_dir: &Path,
        hf_endpoint: &str,
        strata_bin: &str,
    ) -> Result<DownloadJob, String> {
        let dest = models_dir.join("models");
        if self.active_count() >= self.concurrency() {
            return Err(self.slot_error());
        }
        let previous = self.job(&model.id);
        let preserve_bytes = previous
            .as_ref()
            .filter(|j| matches!(j.state, DownloadState::Paused | DownloadState::Failed))
            .map(|j| j.downloaded_bytes)
            .unwrap_or(0);
        let previous_files = previous.map(|j| j.files).unwrap_or_default();
        let now = now_secs();
        let job = DownloadJob {
            id: model.id.clone(),
            display_name: model.display_name.clone(),
            file_name: model.model.clone(),
            dest_path: display_path(&dest),
            state: DownloadState::Queued,
            total_bytes: model.size_bytes,
            downloaded_bytes: preserve_bytes,
            speed_bps: 0,
            eta_secs: None,
            error: None,
            started_at: now,
            updated_at: now,
            kind: "strata".into(),
            files: previous_files,
        };
        {
            let mut map = self.inner.data.lock().unwrap_or_else(|e| e.into_inner());
            map.insert(model.id.clone(), job.clone());
        }
        persist_inner(&self.inner);
        self.spawn_strata_job(
            model.clone(),
            models_dir.to_path_buf(),
            dest,
            hf_endpoint.to_string(),
            strata_bin.to_string(),
        );
        Ok(job)
    }

    fn spawn_strata_job(
        &self,
        model: StrataModel,
        models_dir: PathBuf,
        dest: PathBuf,
        hf_endpoint: String,
        strata_bin: String,
    ) {
        let flag = Arc::new(AtomicU8::new(FLAG_NONE));
        {
            let mut active = self.inner.active.lock().unwrap_or_else(|e| e.into_inner());
            active.insert(model.id.clone(), flag.clone());
        }
        let inner = self.inner.clone();
        let id = model.id.clone();
        let flag_clear = flag.clone();
        tokio::spawn(async move {
            run_strata_job(&inner, &model, &models_dir, &dest, &hf_endpoint, &strata_bin, &flag).await;
            let mut active = inner.active.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(current) = active.get(&id) {
                if Arc::ptr_eq(current, &flag_clear) {
                    active.remove(&id);
                }
            }
        });
    }

    pub fn pause(&self, id: &str) -> Result<DownloadJob, String> {
        let active = self.inner.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(flag) = active.get(id) {
            flag.store(FLAG_PAUSE, Ordering::SeqCst);
            drop(active);
            return self.job(id).ok_or_else(|| "下载任务不存在".into());
        }
        drop(active);
        let Some(job) = self.job(id) else {
            return Err("下载任务不存在".into());
        };
        if !job.state.is_active() {
            return Err("当前状态无法暂停".into());
        }
        set_job(&self.inner, id, true, |j| {
            j.state = DownloadState::Paused;
            j.speed_bps = 0;
            j.eta_secs = None;
        });
        self.job(id).ok_or_else(|| "下载任务不存在".into())
    }

    pub fn cancel(&self, id: &str) -> Result<DownloadJob, String> {
        let Some(job) = self.job(id) else {
            return Err("下载任务不存在".into());
        };
        let active = self.inner.active.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(flag) = active.get(id) {
            flag.store(FLAG_CANCEL, Ordering::SeqCst);
            drop(active);
            return Ok(self.job(id).unwrap_or(job));
        }
        drop(active);
        if job.kind == "strata" {
            if let Some(model) = crate::strata_catalog::find(&job.id) {
                let target = Path::new(&job.dest_path).join(model.target_folder());
                remove_part_files(&target);
            }
            remove_strata_partials(Path::new(&job.dest_path), &job.files);
        } else {
            let p = part_path(Path::new(&job.dest_path));
            let _ = std::fs::remove_file(&p);
            remove_manifest(&p);
        }
        set_job(&self.inner, id, true, |j| {
            j.state = DownloadState::Cancelled;
            j.downloaded_bytes = 0;
            j.speed_bps = 0;
            j.eta_secs = None;
            j.error = None;
            j.files.clear();
        });
        self.job(id).ok_or_else(|| "下载任务不存在".into())
    }

    pub fn remove_job(&self, id: &str) {
        let _ = self.cancel(id);
        {
            let mut map = self.inner.data.lock().unwrap_or_else(|e| e.into_inner());
            map.remove(id);
        }
        persist_inner(&self.inner);
    }
}

fn media_catalog_model(m: &crate::media::catalog::MediaModel, id: &str) -> CatalogModel {
    CatalogModel {
        id: id.to_string(),
        display_name: m.display_name.to_string(),
        family: "MiniMax-H3".into(),
        params: String::new(),
        quant: m.precision.to_string(),
        file_name: m.filename.to_string(),
        repo: m.repo.to_string(),
        size_bytes: m.size_bytes,
        license: String::new(),
        source_url: format!("https://huggingface.co/{}", m.repo),
        capabilities: Vec::new(),
        context_length: 0,
        min_ram_gb: 0,
        recommended_ram_gb: 0,
        description: String::new(),
        recommended: m.recommended,
        sha256: Some(m.sha256.to_string()),
    }
}

fn file_sha256(path: &Path) -> Result<String, String> {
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

const SEGMENT_MIN_TOTAL: u64 = 8 * 1024 * 1024;
const SEGMENT_MIN_SIZE: u64 = 2 * 1024 * 1024;
const SEGMENT_MAX: usize = 16;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct PartSegment {
    start: u64,
    /// Exclusive end offset.
    end: u64,
    /// Next byte to download.
    pos: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ChunkManifest {
    url: String,
    total: u64,
    segments: Vec<PartSegment>,
}

enum SegOutcome {
    Done,
    Paused(u64),
    Cancelled,
    Retry(String),
}

fn chunks_path(part: &Path) -> PathBuf {
    let mut s = part.as_os_str().to_os_string();
    s.push(".chunks");
    PathBuf::from(s)
}

fn remove_manifest(part: &Path) {
    let _ = std::fs::remove_file(chunks_path(part));
}

fn read_manifest(path: &Path, url: &str, total: u64) -> Option<ChunkManifest> {
    let text = std::fs::read_to_string(path).ok()?;
    let m: ChunkManifest = serde_json::from_str(&text).ok()?;
    if m.url != url || m.total != total || m.segments.is_empty() {
        return None;
    }
    let mut cursor = 0u64;
    for seg in &m.segments {
        if seg.start != cursor
            || seg.end <= seg.start
            || seg.end > total
            || seg.pos < seg.start
            || seg.pos > seg.end
        {
            return None;
        }
        cursor = seg.end;
    }
    if cursor != total {
        return None;
    }
    Some(m)
}

fn write_manifest(path: &Path, manifest: &ChunkManifest) {
    let Ok(json) = serde_json::to_vec(manifest) else {
        return;
    };
    let mut tmp = path.as_os_str().to_os_string();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    if std::fs::write(&tmp, json).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

fn build_segments(total: u64, existing: u64, want: usize) -> Vec<PartSegment> {
    if total == 0 {
        return Vec::new();
    }
    if existing >= total {
        return vec![PartSegment {
            start: 0,
            end: total,
            pos: total,
        }];
    }
    let want = want.clamp(1, SEGMENT_MAX);
    let mut out = Vec::new();
    let mut start = 0u64;
    if existing > 0 {
        out.push(PartSegment {
            start: 0,
            end: existing,
            pos: existing,
        });
        start = existing;
    }
    let remaining = total - start;
    let mut n = want;
    let max_by_size = (remaining / SEGMENT_MIN_SIZE).max(1) as usize;
    if n > max_by_size {
        n = max_by_size;
    }
    let chunk = remaining / n as u64;
    for i in 0..n {
        let s = start + chunk * i as u64;
        let e = if i + 1 == n { total } else { s + chunk };
        out.push(PartSegment {
            start: s,
            end: e,
            pos: s,
        });
    }
    out
}

fn prepare_segments(part: &Path, url: &str, total: u64, want: usize) -> Vec<PartSegment> {
    let cp = chunks_path(part);
    if let Some(m) = read_manifest(&cp, url, total) {
        return m.segments;
    }
    remove_manifest(part);
    let existing = file_len(part).min(total);
    let segs = build_segments(total, existing, want);
    let manifest = ChunkManifest {
        url: url.to_string(),
        total,
        segments: segs.clone(),
    };
    write_manifest(&cp, &manifest);
    segs
}

/// Ask the server for the total size with a one-byte Range request. Returns
/// `None` when the server does not support ranges or does not report a size.
async fn probe_range(client: &reqwest::Client, url: &str) -> Option<u64> {
    let resp = client
        .get(url)
        .header("range", "bytes=0-0")
        .header("accept", "*/*")
        .header("accept-encoding", "identity")
        .send()
        .await
        .ok()?;
    if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
        return None;
    }
    resp.headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.rsplit('/').next())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .filter(|t| *t > 0)
}

async fn segment_worker(
    client: reqwest::Client,
    url: String,
    idx: usize,
    positions: Arc<Mutex<Vec<PartSegment>>>,
    file: Arc<tokio::sync::Mutex<tokio::fs::File>>,
    flag: Arc<AtomicU8>,
    stop: Arc<AtomicBool>,
) -> Result<(), String> {
    let mut seg = positions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(idx)
        .cloned()
        .ok_or_else(|| "分段状态缺失".to_string())?;
    let mut tries = 0u32;
    loop {
        if flag.load(Ordering::SeqCst) != FLAG_NONE || stop.load(Ordering::SeqCst) {
            return Ok(());
        }
        if seg.pos >= seg.end {
            return Ok(());
        }
        let req = client
            .get(&url)
            .header("range", format!("bytes={}-{}", seg.pos, seg.end - 1))
            .header("accept", "*/*")
            .header("accept-encoding", "identity");
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                tries += 1;
                if tries >= 4 {
                    return Err(format!("连接中断：{e}"));
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
        };
        if resp.status() != reqwest::StatusCode::PARTIAL_CONTENT {
            tries += 1;
            if tries >= 4 {
                return Err(format!(
                    "服务器未按分段返回数据（HTTP {}）",
                    resp.status().as_u16()
                ));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            continue;
        }
        let mut stream = resp.bytes_stream();
        let mut bad: Option<String> = None;
        while seg.pos < seg.end {
            if flag.load(Ordering::SeqCst) != FLAG_NONE || stop.load(Ordering::SeqCst) {
                return Ok(());
            }
            let next = tokio::time::timeout(Duration::from_secs(30), stream.next()).await;
            let chunk = match next {
                Ok(Some(Ok(c))) => c,
                Ok(Some(Err(e))) => {
                    bad = Some(format!("下载中断：{e}"));
                    break;
                }
                Ok(None) => {
                    if seg.pos < seg.end {
                        bad = Some("连接提前结束".into());
                    }
                    break;
                }
                Err(_) => {
                    bad = Some("连接超时（30 秒无数据）".into());
                    break;
                }
            };
            if chunk.is_empty() {
                continue;
            }
            let remaining = (seg.end - seg.pos) as usize;
            let data = if chunk.len() > remaining {
                &chunk[..remaining]
            } else {
                &chunk[..]
            };
            {
                let mut f = file.lock().await;
                f.seek(SeekFrom::Start(seg.pos))
                    .await
                    .map_err(|e| format!("无法写入模型文件：{e}"))?;
                f.write_all(data)
                    .await
                    .map_err(|e| format!("无法写入模型文件：{e}"))?;
            }
            seg.pos += data.len() as u64;
            if let Some(slot) = positions
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(idx)
            {
                slot.pos = seg.pos;
            }
        }
        if seg.pos >= seg.end {
            return Ok(());
        }
        tries += 1;
        if tries >= 4 {
            return Err(bad.unwrap_or_else(|| "分段下载失败".into()));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_segmented(
    inner: &Arc<Inner>,
    id: &str,
    client: &reqwest::Client,
    url: &str,
    part: &Path,
    total: u64,
    segments: Vec<PartSegment>,
    flag: &Arc<AtomicU8>,
) -> SegOutcome {
    let file = match tokio::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(part)
        .await
    {
        Ok(f) => f,
        Err(e) => return SegOutcome::Retry(format!("无法写入 {}：{e}", part.display())),
    };
    if let Err(e) = file.set_len(total).await {
        return SegOutcome::Retry(format!("无法分配模型文件空间：{e}"));
    }
    let file = Arc::new(tokio::sync::Mutex::new(file));
    let positions = Arc::new(Mutex::new(segments));
    let initial: u64 = positions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|s| s.pos.saturating_sub(s.start))
        .sum();

    set_job(inner, id, true, |j| {
        j.state = DownloadState::Downloading;
        j.total_bytes = total;
        j.downloaded_bytes = initial;
        j.error = None;
    });

    let stop = Arc::new(AtomicBool::new(false));
    let mut handles: JoinSet<Result<(), String>> = JoinSet::new();
    for (idx, seg) in positions
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .enumerate()
    {
        if seg.pos >= seg.end {
            continue;
        }
        handles.spawn(segment_worker(
            client.clone(),
            url.to_string(),
            idx,
            positions.clone(),
            file.clone(),
            flag.clone(),
            stop.clone(),
        ));
    }

    let cp = chunks_path(part);
    let mut tick = tokio::time::interval(Duration::from_millis(300));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    tick.tick().await;
    let mut last_tick = Instant::now();
    let mut last_bytes = initial;
    let mut speed = 0.0f64;
    let mut last_save = Instant::now();
    let mut first_error: Option<String> = None;
    let mut stopped: Option<DownloadState> = None;

    loop {
        match flag.load(Ordering::SeqCst) {
            FLAG_PAUSE => stopped = Some(DownloadState::Paused),
            FLAG_CANCEL => stopped = Some(DownloadState::Cancelled),
            _ => {}
        }
        if stopped.is_some() || first_error.is_some() {
            stop.store(true, Ordering::SeqCst);
            handles.abort_all();
            while handles.join_next().await.is_some() {}
            break;
        }
        if handles.is_empty() {
            break;
        }
        let downloaded: u64 = {
            let guard = positions.lock().unwrap_or_else(|e| e.into_inner());
            guard.iter().map(|s| s.pos.saturating_sub(s.start)).sum()
        };
        let elapsed = last_tick.elapsed().as_secs_f64();
        if elapsed >= 0.25 {
            let inst = downloaded.saturating_sub(last_bytes) as f64 / elapsed;
            speed = if speed <= 0.0 {
                inst
            } else {
                speed * 0.55 + inst * 0.45
            };
            last_tick = Instant::now();
            last_bytes = downloaded;
            let eta = if speed > 1024.0 && total > downloaded {
                Some(((total - downloaded) as f64 / speed) as u64)
            } else {
                None
            };
            let speed_bps = speed.round() as u64;
            set_job(inner, id, false, |j| {
                j.state = DownloadState::Downloading;
                j.downloaded_bytes = downloaded;
                j.total_bytes = total;
                j.speed_bps = speed_bps;
                j.eta_secs = eta;
            });
        }
        if last_save.elapsed() >= Duration::from_secs(2) {
            let manifest = ChunkManifest {
                url: url.to_string(),
                total,
                segments: positions.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            };
            write_manifest(&cp, &manifest);
            last_save = Instant::now();
        }
        tokio::select! {
            _ = tick.tick() => {}
            res = handles.join_next() => {
                match res {
                    Some(Ok(Ok(()))) => {}
                    Some(Ok(Err(e))) => {
                        if first_error.is_none() {
                            first_error = Some(e);
                        }
                    }
                    Some(Err(e)) if !e.is_cancelled() => {
                        if first_error.is_none() {
                            first_error = Some(format!("下载任务异常：{e}"));
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let final_positions = positions.lock().unwrap_or_else(|e| e.into_inner()).clone();
    write_manifest(
        &cp,
        &ChunkManifest {
            url: url.to_string(),
            total,
            segments: final_positions.clone(),
        },
    );
    let downloaded: u64 = final_positions
        .iter()
        .map(|s| s.pos.saturating_sub(s.start))
        .sum();

    if let Some(state) = stopped {
        return match state {
            DownloadState::Paused => SegOutcome::Paused(downloaded),
            _ => SegOutcome::Cancelled,
        };
    }
    if let Some(err) = first_error {
        set_job(inner, id, false, |j| {
            j.downloaded_bytes = downloaded;
            j.total_bytes = total;
            j.speed_bps = 0;
            j.error = Some(err.clone());
        });
        return SegOutcome::Retry(err);
    }
    if final_positions.iter().any(|s| s.pos < s.end) {
        return SegOutcome::Retry(format!(
            "下载不完整：已下载 {downloaded} / 共 {total} 字节"
        ));
    }
    if let Err(e) = file.lock().await.flush().await {
        return SegOutcome::Retry(format!("无法写入模型文件：{e}"));
    }
    set_job(inner, id, false, |j| {
        j.downloaded_bytes = total;
        j.total_bytes = total;
    });
    SegOutcome::Done
}

async fn run_job(inner: &Arc<Inner>, model: &CatalogModel, dest: &Path, urls: &[String], flag: &Arc<AtomicU8>) {
    let id = model.id.as_str();
    let part = part_path(dest);

    let proxy = inner.proxy.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let client = match apply_proxy(
        reqwest::Client::builder()
            .user_agent("FineStar/0.1")
            .connect_timeout(Duration::from_secs(20)),
        &proxy,
    )
    .build()
    {
        Ok(c) => c,
        Err(e) => {
            set_job(inner, id, true, |j| {
                j.state = DownloadState::Failed;
                j.error = Some(format!("初始化下载客户端失败：{e}"));
                j.speed_bps = 0;
            });
            return;
        }
    };

    let mut errors: Vec<String> = Vec::new();
    'urls: for url in urls {
        if flag.load(Ordering::SeqCst) != FLAG_NONE {
            break;
        }
        'attempt: for attempt in 0..3u32 {
        if flag.load(Ordering::SeqCst) != FLAG_NONE {
            break 'urls;
        }
        let want_segments = (*inner.segments.lock().unwrap_or_else(|e| e.into_inner())) as usize;
        if want_segments > 1 && (model.size_bytes == 0 || model.size_bytes >= SEGMENT_MIN_TOTAL) {
            if let Some(total) = probe_range(&client, url).await {
                if total >= SEGMENT_MIN_TOTAL {
                    let segments = prepare_segments(&part, url, total, want_segments);
                    match run_segmented(inner, id, &client, url, &part, total, segments, flag).await {
                        SegOutcome::Done => {
                            if let Some(expected) = model.sha256.as_deref().filter(|s| !s.is_empty()) {
                                set_job(inner, id, true, |j| {
                                    j.state = DownloadState::Verifying;
                                    j.speed_bps = 0;
                                    j.eta_secs = None;
                                });
                                let part_for_hash = part.clone();
                                let expected_owned = expected.to_string();
                                let actual = tokio::task::spawn_blocking(move || file_sha256(&part_for_hash)).await;
                                let check = match actual {
                                    Ok(Ok(got)) if got.eq_ignore_ascii_case(&expected_owned) => Ok(()),
                                    Ok(Ok(got)) => Err(format!(
                                        "SHA-256 校验失败：期望 {expected_owned}，实际 {got}"
                                    )),
                                    Ok(Err(e)) => Err(e),
                                    Err(e) => Err(format!("校验任务失败 {e}")),
                                };
                                if let Err(err) = check {
                                    let _ = std::fs::remove_file(&part);
                                    remove_manifest(&part);
                                    errors.push(format!("{url}：{err}"));
                                    continue 'urls;
                                }
                            }
                            remove_manifest(&part);
                            finalize(inner, &part, dest, total);
                            return;
                        }
                        SegOutcome::Paused(downloaded) => {
                            set_job(inner, id, true, |j| {
                                j.state = DownloadState::Paused;
                                j.downloaded_bytes = downloaded;
                                j.total_bytes = total;
                                j.speed_bps = 0;
                                j.eta_secs = None;
                            });
                            return;
                        }
                        SegOutcome::Cancelled => {
                            let _ = std::fs::remove_file(&part);
                            remove_manifest(&part);
                            set_job(inner, id, true, |j| {
                                j.state = DownloadState::Cancelled;
                                j.downloaded_bytes = 0;
                                j.speed_bps = 0;
                                j.eta_secs = None;
                                j.error = None;
                            });
                            return;
                        }
                        SegOutcome::Retry(err) => {
                            if attempt < 2 && flag.load(Ordering::SeqCst) == FLAG_NONE {
                                tokio::time::sleep(Duration::from_secs(1)).await;
                                continue 'attempt;
                            }
                            errors.push(format!("{url}：{err}"));
                            continue 'urls;
                        }
                    }
                }
            }
        }
        remove_manifest(&part);
        let existing = file_len(&part);
        let mut req = client.get(url).header("accept", "*/*");
        if existing > 0 {
            req = req.header("range", format!("bytes={existing}-"));
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue 'attempt;
                }
                errors.push(format!("{url}：{e}"));
                continue 'urls;
            }
        };
        let status = resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            if let Some(total) = resp
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit('/').next())
                .and_then(|v| v.trim().parse::<u64>().ok())
            {
                if existing == total && total > 0 {
                    finalize(inner, &part, dest, total);
                    return;
                }
            }
            let _ = std::fs::remove_file(&part);
            errors.push(format!("{url}：HTTP 416"));
            continue 'urls;
        }
        if !status.is_success() {
            errors.push(format!("{url}：HTTP {}", status.as_u16()));
            continue 'urls;
        }

        let partial = status == reqwest::StatusCode::PARTIAL_CONTENT;
        let content_len = resp
            .headers()
            .get("content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<u64>().ok());
        let (mut downloaded, total) = if partial && existing > 0 {
            let total = content_len.map(|len| existing + len).unwrap_or(model.size_bytes);
            (existing, total)
        } else {
            let total = content_len.unwrap_or(model.size_bytes);
            (0u64, total)
        };
        let mut file = match if partial && existing > 0 {
            tokio::fs::OpenOptions::new().append(true).open(&part).await
        } else {
            tokio::fs::File::create(&part).await
        } {
            Ok(f) => f,
            Err(e) => {
                errors.push(format!("无法写入 {}：{e}", part.display()));
                continue 'urls;
            }
        };

        set_job(inner, id, true, |j| {
            j.state = DownloadState::Downloading;
            j.total_bytes = total;
            j.downloaded_bytes = downloaded;
            j.error = None;
        });

        let mut stream = resp.bytes_stream();
        let mut last_tick = Instant::now();
        let mut last_bytes = downloaded;
        let mut speed: f64 = 0.0;
        let mut stream_err: Option<String> = None;
        let mut stop_state: Option<DownloadState> = None;
        loop {
            match flag.load(Ordering::SeqCst) {
                FLAG_PAUSE => {
                    stop_state = Some(DownloadState::Paused);
                    break;
                }
                FLAG_CANCEL => {
                    stop_state = Some(DownloadState::Cancelled);
                    break;
                }
                _ => {}
            }
            let next = tokio::time::timeout(Duration::from_secs(30), stream.next()).await;
            let chunk = match next {
                Ok(Some(Ok(chunk))) => chunk,
                Ok(Some(Err(e))) => {
                    stream_err = Some(format!("下载中断：{e}"));
                    break;
                }
                Ok(None) => break,
                Err(_) => {
                    stream_err = Some("连接超时（30 秒无数据）".into());
                    break;
                }
            };
            if let Err(e) = file.write_all(&chunk).await {
                stream_err = Some(format!("无法写入模型文件：{e}"));
                break;
            }
            downloaded += chunk.len() as u64;
            let elapsed = last_tick.elapsed().as_secs_f64();
            if elapsed >= 0.35 {
                let inst = (downloaded.saturating_sub(last_bytes)) as f64 / elapsed;
                speed = if speed <= 0.0 { inst } else { speed * 0.55 + inst * 0.45 };
                last_tick = Instant::now();
                last_bytes = downloaded;
                let eta = if speed > 1024.0 && total > downloaded {
                    Some(((total - downloaded) as f64 / speed) as u64)
                } else {
                    None
                };
                let speed_bps = speed.round() as u64;
                set_job(inner, id, false, |j| {
                    j.downloaded_bytes = downloaded;
                    j.total_bytes = total;
                    j.speed_bps = speed_bps;
                    j.eta_secs = eta;
                });
            }
        }
        let _ = file.flush().await;
        drop(file);

        if let Some(state) = stop_state {
            if state == DownloadState::Paused {
                set_job(inner, id, true, |j| {
                    j.state = DownloadState::Paused;
                    j.downloaded_bytes = downloaded;
                    j.total_bytes = total;
                    j.speed_bps = 0;
                    j.eta_secs = None;
                });
            } else {
                let _ = tokio::fs::remove_file(&part).await;
                set_job(inner, id, true, |j| {
                    j.state = DownloadState::Cancelled;
                    j.downloaded_bytes = 0;
                    j.speed_bps = 0;
                    j.eta_secs = None;
                    j.error = None;
                });
            }
            return;
        }
        if stream_err.is_none() && total > 0 && downloaded < total {
            stream_err = Some(format!("下载不完整：已下载 {downloaded} / 共 {total} 字节"));
        }
        if stream_err.is_none() && downloaded == 0 {
            stream_err = Some("服务器返回空文件".into());
        }
        if let Some(err) = stream_err {
            set_job(inner, id, false, |j| {
                j.downloaded_bytes = downloaded;
                j.total_bytes = total;
                j.speed_bps = 0;
                j.error = Some(err.clone());
            });
            if attempt < 2 && flag.load(Ordering::SeqCst) == FLAG_NONE {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue 'attempt;
            }
            errors.push(format!("{url}：{err}"));
            continue 'urls;
        }
        let total = if total > 0 { total } else { downloaded };
        set_job(inner, id, false, |j| {
            j.downloaded_bytes = downloaded;
            j.total_bytes = total;
        });
        if let Some(expected) = model.sha256.as_deref().filter(|s| !s.is_empty()) {
            set_job(inner, id, true, |j| {
                j.state = DownloadState::Verifying;
                j.speed_bps = 0;
                j.eta_secs = None;
            });
            let part_for_hash = part.clone();
            let expected_owned = expected.to_string();
            let actual = tokio::task::spawn_blocking(move || file_sha256(&part_for_hash)).await;
            match actual {
                Ok(Ok(got)) if got.eq_ignore_ascii_case(&expected_owned) => {}
                Ok(Ok(got)) => {
                    let _ = tokio::fs::remove_file(&part).await;
                    let err = format!("SHA-256 校验失败：期望 {expected_owned}，实际 {got}");
                    errors.push(format!("{url}：{err}"));
                    continue 'urls;
                }
                Ok(Err(e)) => {
                    errors.push(format!("{url}：{e}"));
                    continue 'urls;
                }
                Err(e) => {
                    errors.push(format!("{url}：校验任务失败 {e}"));
                    continue 'urls;
                }
            }
        }
        finalize(inner, &part, dest, total);
        return;
        }
    }

    match flag.load(Ordering::SeqCst) {
        FLAG_PAUSE => {
            set_job(inner, id, true, |j| {
                j.state = DownloadState::Paused;
                j.speed_bps = 0;
                j.eta_secs = None;
            });
        }
        FLAG_CANCEL => {
            let _ = std::fs::remove_file(&part);
            set_job(inner, id, true, |j| {
                j.state = DownloadState::Cancelled;
                j.downloaded_bytes = 0;
                j.speed_bps = 0;
                j.eta_secs = None;
            });
        }
        _ => {
            let message = if errors.is_empty() {
                "没有可用的下载地址".to_string()
            } else {
                errors.join("；")
            };
            set_job(inner, id, true, |j| {
                j.state = DownloadState::Failed;
                j.speed_bps = 0;
                j.eta_secs = None;
                j.error = Some(message);
            });
        }
    }
}

async fn run_strata_job(
    inner: &Arc<Inner>,
    model: &StrataModel,
    models_dir: &Path,
    dest: &Path,
    hf_endpoint: &str,
    strata_bin: &str,
    flag: &Arc<AtomicU8>,
) {
    let id = model.id.as_str();
    let previous_files = inner
        .data
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(id)
        .map(|j| j.files.clone())
        .unwrap_or_default();
    let mut state = StrataRunState {
        files: previous_files,
        labels: HashMap::new(),
        last_tick: Instant::now(),
        last_done: 0,
        speed: 0.0,
        json_error: None,
        done_exit: None,
        saw_progress: false,
        last_stderr: String::new(),
    };
    let mut cmd = match build_strata_installer(strata_bin, model, models_dir, hf_endpoint) {
        Ok(cmd) => cmd,
        Err(e) => {
            set_job(inner, id, true, |j| {
                j.state = DownloadState::Failed;
                j.speed_bps = 0;
                j.eta_secs = None;
                j.error = Some(e);
            });
            return;
        }
    };
    let proxy = inner.proxy.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if proxy.eq_ignore_ascii_case("direct") {
        cmd.env("NO_PROXY", "*").env("no_proxy", "*");
    } else if !proxy.is_empty() && !proxy.eq_ignore_ascii_case("system") {
        cmd.env("HTTP_PROXY", &proxy)
            .env("HTTPS_PROXY", &proxy)
            .env("ALL_PROXY", &proxy)
            .env("http_proxy", &proxy)
            .env("https_proxy", &proxy);
    }
    let mut child = match cmd.spawn() {
        Ok(child) => child,
        Err(e) => {
            set_job(inner, id, true, |j| {
                j.state = DownloadState::Failed;
                j.speed_bps = 0;
                j.eta_secs = None;
                j.error = Some(format!("无法启动 Strata 安装器：{e}"));
            });
            return;
        }
    };
    set_job(inner, id, true, |j| {
        j.state = DownloadState::Downloading;
        j.error = None;
        j.speed_bps = 0;
        j.eta_secs = None;
    });

    // Read raw bytes and decode them with the OS code page so non-UTF-8 output
    // from Windows launchers / Python does not abort the stream or turn into mojibake.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(u8, Option<String>)>();
    let mut readers_open = 0usize;
    if let Some(out) = child.stdout.take() {
        readers_open += 1;
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(out);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        while matches!(buf.last(), Some(b'\n' | b'\r')) {
                            buf.pop();
                        }
                        let line = crate::process::decode_output(&buf);
                        if tx.send((0, Some(line))).is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = tx.send((0, None));
        });
    }
    if let Some(err) = child.stderr.take() {
        readers_open += 1;
        let tx = tx.clone();
        tokio::spawn(async move {
            let mut reader = BufReader::new(err);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match reader.read_until(b'\n', &mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        while matches!(buf.last(), Some(b'\n' | b'\r')) {
                            buf.pop();
                        }
                        let line = crate::process::decode_output(&buf);
                        if tx.send((1, Some(line))).is_err() {
                            return;
                        }
                    }
                }
            }
            let _ = tx.send((1, None));
        });
    }
    drop(tx);
    let mut tick = tokio::time::interval(Duration::from_millis(150));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut stopped: Option<DownloadState> = None;
    while readers_open > 0 {
        tokio::select! {
            _ = tick.tick() => {
                match flag.load(Ordering::SeqCst) {
                    FLAG_PAUSE => {
                        stopped = Some(DownloadState::Paused);
                        break;
                    }
                    FLAG_CANCEL => {
                        stopped = Some(DownloadState::Cancelled);
                        break;
                    }
                    _ => {}
                }
            }
            msg = rx.recv() => {
                match msg {
                    Some((0, Some(line))) => apply_strata_event(inner, id, &line, &mut state),
                    Some((1, Some(line))) => {
                        let text = line.trim();
                        if !text.is_empty() {
                            if !state.last_stderr.is_empty() {
                                state.last_stderr.push('\n');
                            }
                            state.last_stderr.push_str(text);
                            if state.last_stderr.chars().count() > 4000 {
                                state.last_stderr = tail_chars(&state.last_stderr, 4000);
                            }
                        }
                    }
                    Some((_, None)) => {
                        readers_open = readers_open.saturating_sub(1);
                    }
                    _ => {}
                }
            }
        }
    }

    if let Some(target_state) = stopped {
        stop_strata_process(&mut child).await;
        if target_state == DownloadState::Paused {
            set_job(inner, id, true, |j| {
                j.state = DownloadState::Paused;
                j.speed_bps = 0;
                j.eta_secs = None;
                j.files = state.files.clone();
            });
        } else {
            remove_part_files(&dest.join(model.target_folder()));
            remove_strata_partials(dest, &state.files);
            set_job(inner, id, true, |j| {
                j.state = DownloadState::Cancelled;
                j.downloaded_bytes = 0;
                j.speed_bps = 0;
                j.eta_secs = None;
                j.error = None;
                j.files.clear();
            });
        }
        return;
    }

    let status = child.wait().await;
    let exit_ok = status.as_ref().map(|s| s.success()).unwrap_or(false)
        && state.done_exit.unwrap_or(0) == 0;
    if exit_ok && state.json_error.is_none() {
        set_job(inner, id, true, |j| {
            j.state = DownloadState::Ready;
            j.speed_bps = 0;
            j.eta_secs = None;
            j.error = None;
            j.files = state.files.clone();
            if j.total_bytes > 0 {
                j.downloaded_bytes = j.total_bytes;
            } else {
                let total = j.downloaded_bytes;
                j.total_bytes = total;
            }
        });
    } else {
        let message = if let Some(error) = state.json_error {
            error
        } else {
            let mut message = match status.as_ref().ok().and_then(|s| s.code()) {
                Some(code) => format!("Strata 安装失败（退出码 {code}）"),
                None => "Strata 安装失败".to_string(),
            };
            let detail = tail_chars(state.last_stderr.trim(), 500);
            if !detail.is_empty() {
                message.push('：');
                message.push_str(&detail);
            }
            message
        };
        set_job(inner, id, true, |j| {
            j.state = DownloadState::Failed;
            j.speed_bps = 0;
            j.eta_secs = None;
            j.error = Some(message);
            j.files = state.files.clone();
        });
    }
}

fn finalize(inner: &Arc<Inner>, part: &Path, dest: &Path, total: u64) {
    let id = dest
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_string();
    let job_id = {
        let map = inner.data.lock().unwrap_or_else(|e| e.into_inner());
        map.iter()
            .find(|(_, j)| part_path(Path::new(&j.dest_path)) == part)
            .map(|(k, _)| k.clone())
            .unwrap_or(id)
    };
    set_job(inner, &job_id, true, |j| {
        j.state = DownloadState::Verifying;
        j.total_bytes = total;
        j.speed_bps = 0;
        j.eta_secs = None;
    });
    let size = file_len(part);
    if size == 0 {
        set_job(inner, &job_id, true, |j| {
            j.state = DownloadState::Failed;
            j.error = Some("下载完成但文件为空".into());
        });
        return;
    }
    if total > 0 && size != total {
        set_job(inner, &job_id, true, |j| {
            j.state = DownloadState::Failed;
            j.error = Some(format!("文件大小不符：期望 {total} 字节，实际 {size} 字节"));
        });
        return;
    }
    remove_manifest(part);
    let _ = std::fs::remove_file(dest);
    match std::fs::rename(part, dest) {
        Ok(()) => {
            let final_size = file_len(dest);
            set_job(inner, &job_id, true, |j| {
                j.state = DownloadState::Ready;
                j.downloaded_bytes = final_size;
                j.total_bytes = final_size;
                j.speed_bps = 0;
                j.eta_secs = None;
                j.error = None;
                j.dest_path = display_path(dest);
            });
        }
        Err(e) => {
            set_job(inner, &job_id, true, |j| {
                j.state = DownloadState::Failed;
                j.error = Some(format!("无法移动到模型目录：{e}"));
            });
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::extract::State;
    use axum::http::{header, HeaderMap, StatusCode};
    use axum::response::Response;
    use axum::routing::get;
    use axum::Router;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finestar-downloads-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn fake_model() -> CatalogModel {
        CatalogModel {
            id: "test-model".into(),
            display_name: "Test Model".into(),
            family: "Test".into(),
            params: "1B".into(),
            quant: "Q4_K_M".into(),
            file_name: "test.gguf".into(),
            repo: "test/model".into(),
            size_bytes: 11,
            license: "MIT".into(),
            source_url: "https://example.com".into(),
            capabilities: vec![],
            context_length: 4096,
            min_ram_gb: 1,
            recommended_ram_gb: 2,
            description: String::new(),
            recommended: false,
            sha256: None,
        }
    }

    async fn range_handler(headers: HeaderMap) -> Response {
        let body = b"hello world".to_vec();
        if let Some(range) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
            if let Some(start) = range
                .strip_prefix("bytes=")
                .and_then(|r| r.split('-').next())
                .and_then(|s| s.parse::<usize>().ok())
            {
                if start >= body.len() {
                    return Response::builder()
                        .status(StatusCode::RANGE_NOT_SATISFIABLE)
                        .header("content-range", format!("bytes */{}", body.len()))
                        .body(Body::empty())
                        .unwrap();
                }
                return Response::builder()
                    .status(StatusCode::PARTIAL_CONTENT)
                    .header(
                        "content-range",
                        format!("bytes {}-{}/{}", start, body.len() - 1, body.len()),
                    )
                    .header("content-length", (body.len() - start).to_string())
                    .body(Body::from(body[start..].to_vec()))
                    .unwrap();
            }
        }
        Response::builder()
            .status(StatusCode::OK)
            .header("content-length", body.len().to_string())
            .body(Body::from(body))
            .unwrap()
    }

    async fn wait_terminal(job_id: &str, mgr: &DownloadManager) -> DownloadJob {
        for _ in 0..800 {
            let job = mgr.job(job_id).unwrap();
            if matches!(
                job.state,
                DownloadState::Ready | DownloadState::Failed | DownloadState::Cancelled
            ) {
                return job;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        mgr.job(job_id).unwrap()
    }

    #[tokio::test]
    async fn downloads_via_range_server_and_marks_ready() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/test.gguf", get(range_handler))).await.ok();
        });
        let root = temp("ok");
        let mgr = DownloadManager::new(&root);
        let model = fake_model();
        let dest = root.join("models").join("test-model").join("test.gguf");
        mgr.spawn_job(model.clone(), dest.clone(), vec![format!("http://{addr}/test.gguf")]);
        let job = wait_terminal("test-model", &mgr).await;
        assert_eq!(job.state, DownloadState::Ready, "error: {:?}", job.error);
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
        assert_eq!(job.downloaded_bytes, 11);
    }

    #[tokio::test]
    async fn resumes_from_existing_part_file() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, Router::new().route("/test.gguf", get(range_handler))).await.ok();
        });
        let root = temp("resume");
        let model = fake_model();
        let dest = root.join("models").join("test-model").join("test.gguf");
        std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
        std::fs::write(part_path(&dest), b"hello ").unwrap();
        let mgr = DownloadManager::new(&root);
        mgr.spawn_job(model, dest.clone(), vec![format!("http://{addr}/test.gguf")]);
        let job = wait_terminal("test-model", &mgr).await;
        assert_eq!(job.state, DownloadState::Ready, "error: {:?}", job.error);
        assert_eq!(std::fs::read(&dest).unwrap(), b"hello world");
    }

    async fn big_range_handler(
        State(body): State<Arc<Vec<u8>>>,
        headers: HeaderMap,
    ) -> Response {
        let len = body.len();
        if let Some(spec) = headers.get(header::RANGE).and_then(|v| v.to_str().ok()) {
            if let Some(rest) = spec.strip_prefix("bytes=") {
                let mut parts = rest.split('-');
                let start = parts.next().and_then(|s| s.parse::<usize>().ok());
                let end = parts
                    .next()
                    .and_then(|s| if s.is_empty() { None } else { s.parse::<usize>().ok() });
                if let Some(start) = start {
                    if start >= len {
                        return Response::builder()
                            .status(StatusCode::RANGE_NOT_SATISFIABLE)
                            .header("content-range", format!("bytes */{len}"))
                            .body(Body::empty())
                            .unwrap();
                    }
                    let end = end.unwrap_or(len - 1).min(len - 1);
                    if end < start {
                        return Response::builder()
                            .status(StatusCode::RANGE_NOT_SATISFIABLE)
                            .header("content-range", format!("bytes */{len}"))
                            .body(Body::empty())
                            .unwrap();
                    }
                    return Response::builder()
                        .status(StatusCode::PARTIAL_CONTENT)
                        .header("content-range", format!("bytes {start}-{end}/{len}"))
                        .header("content-length", (end - start + 1).to_string())
                        .body(Body::from(body[start..=end].to_vec()))
                        .unwrap();
                }
            }
        }
        Response::builder()
            .status(StatusCode::OK)
            .header("content-length", len.to_string())
            .body(Body::from(body.as_ref().clone()))
            .unwrap()
    }

    #[tokio::test]
    async fn downloads_large_file_in_parallel_segments() {
        let body: Arc<Vec<u8>> = Arc::new((0..(SEGMENT_MIN_TOTAL as usize + 12_345)).map(|i| (i % 251) as u8).collect());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let served = body.clone();
        tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new()
                    .route("/big.gguf", get(big_range_handler))
                    .with_state(served),
            )
            .await
            .ok();
        });
        let root = temp("segments");
        let mgr = DownloadManager::new(&root);
        let mut model = fake_model();
        model.file_name = "big.gguf".into();
        model.size_bytes = body.len() as u64;
        let dest = root.join("models").join("test-model").join("big.gguf");
        mgr.spawn_job(model, dest.clone(), vec![format!("http://{addr}/big.gguf")]);
        let job = wait_terminal("test-model", &mgr).await;
        assert_eq!(job.state, DownloadState::Ready, "error: {:?}", job.error);
        assert_eq!(&std::fs::read(&dest).unwrap()[..], &body[..]);
        assert!(!chunks_path(&dest).exists());
        assert!(!part_path(&dest).exists());
    }

    #[test]
    fn segments_cover_file_and_resume_manifest_roundtrip() {
        let segs = build_segments(100, 0, 4);
        assert_eq!(segs.len(), 1, "small files use a single segment");
        let total = 40 * 1024 * 1024;
        let segs = build_segments(total, 0, 8);
        assert_eq!(segs.len(), 8);
        assert_eq!(segs.first().unwrap().start, 0);
        assert_eq!(segs.last().unwrap().end, total);
        for pair in segs.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
        let resumed = build_segments(total, 5 * 1024 * 1024, 8);
        assert_eq!(resumed[0].pos, 5 * 1024 * 1024);
        assert_eq!(resumed[0].end, 5 * 1024 * 1024);
        assert_eq!(resumed.last().unwrap().end, total);

        let dir = temp("manifest");
        let path = dir.join("x.part.chunks");
        let manifest = ChunkManifest {
            url: "http://example/x".into(),
            total,
            segments: segs.clone(),
        };
        write_manifest(&path, &manifest);
        let loaded = read_manifest(&path, "http://example/x", total).unwrap();
        assert_eq!(loaded.segments.len(), 8);
        assert!(read_manifest(&path, "http://example/y", total).is_none());
        assert!(read_manifest(&path, "http://example/x", total + 1).is_none());
    }

    #[tokio::test]
    async fn failed_candidates_leave_failed_job_with_error() {
        let root = temp("fail");
        let mgr = DownloadManager::new(&root);
        let model = fake_model();
        let dest = root.join("models").join("test-model").join("test.gguf");
        mgr.spawn_job(model.clone(), dest.clone(), vec!["http://127.0.0.1:1/nope.gguf".into()]);
        let job = wait_terminal("test-model", &mgr).await;
        assert_eq!(job.state, DownloadState::Failed);
        assert!(job.error.is_some());
        assert!(!dest.exists());
    }
}
