use futures_util::StreamExt;
use serde::Serialize;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

const TAILSCALE_MAC_PKG: &str = "https://pkgs.tailscale.com/stable/Tailscale-latest-macos.pkg";
const TAILSCALE_WIN_LATEST: &str = "https://pkgs.tailscale.com/stable/tailscale-setup-latest.exe";
const TAILSCALE_LINUX_SH: &str = "https://tailscale.com/install.sh";
const STRATA_INSTALL_SH: &str = "https://github.com/Niko1221/Strata/releases/latest/download/install.sh";
const STRATA_INSTALL_PS1: &str = "https://github.com/Niko1221/Strata/releases/latest/download/install.ps1";

/// Component key for Tailscale installer progress.
pub const COMPONENT_TAILSCALE: &str = "tailscale";
/// Component key for Strata installer progress.
pub const COMPONENT_STRATA: &str = "strata";
/// Component key for llama.cpp installer progress.
pub const COMPONENT_LLAMA: &str = "llamacpp";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum InstallPhase {
    Idle,
    Resolving,
    Downloading,
    Installing,
    Done,
    Failed,
}

/// Live progress of a Tailscale / Strata install or update, polled by the UI
/// while the install request is running.
#[derive(Debug, Clone, Serialize)]
pub struct InstallProgress {
    pub component: String,
    pub phase: InstallPhase,
    pub message: String,
    pub url: String,
    /// Local file the download is written to (shown in the UI so users know where it lands).
    pub dest: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub percent: Option<f64>,
    pub speed_bps: u64,
    pub error: Option<String>,
    pub updated_at: i64,
    pub paused: bool,
    pub pausable: bool,
}

fn progress_map() -> &'static Mutex<HashMap<&'static str, InstallProgress>> {
    static MAP: OnceLock<Mutex<HashMap<&'static str, InstallProgress>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pause_flags() -> &'static Mutex<HashMap<&'static str, Arc<AtomicBool>>> {
    static FLAGS: OnceLock<Mutex<HashMap<&'static str, Arc<AtomicBool>>>> = OnceLock::new();
    FLAGS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn pause_flag(component: &'static str) -> Arc<AtomicBool> {
    let mut map = pause_flags().lock().unwrap_or_else(|e| e.into_inner());
    map.entry(component)
        .or_insert_with(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

fn now_millis() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn empty_progress(component: &'static str) -> InstallProgress {
    InstallProgress {
        component: component.to_string(),
        phase: InstallPhase::Idle,
        message: String::new(),
        url: String::new(),
        dest: String::new(),
        downloaded: 0,
        total: None,
        percent: None,
        speed_bps: 0,
        error: None,
        updated_at: now_millis(),
        paused: false,
        pausable: false,
    }
}

fn update_progress(component: &'static str, f: impl FnOnce(&mut InstallProgress)) {
    let mut map = progress_map().lock().unwrap_or_else(|e| e.into_inner());
    let p = map.entry(component).or_insert_with(|| empty_progress(component));
    f(p);
    p.updated_at = now_millis();
}

fn begin(component: &'static str, phase: InstallPhase, message: &str) {
    let mut fresh = empty_progress(component);
    fresh.phase = phase;
    fresh.message = message.to_string();
    let mut map = progress_map().lock().unwrap_or_else(|e| e.into_inner());
    map.insert(component, fresh);
}

fn finish(component: &'static str, result: &Result<String, String>) {
    update_progress(component, |p| match result {
        Ok(message) => {
            p.phase = InstallPhase::Done;
            p.speed_bps = 0;
            p.paused = false;
            p.pausable = false;
            p.error = None;
            p.message = message.clone();
            if p.total.is_some() {
                p.percent = Some(100.0);
            }
        }
        Err(e) => {
            p.phase = InstallPhase::Failed;
            p.speed_bps = 0;
            p.paused = false;
            p.pausable = false;
            p.error = Some(e.clone());
            p.message = e.clone();
        }
    });
}

/// Latest known progress for a component (`tailscale` or `strata`).
pub fn progress(component: &str) -> Option<InstallProgress> {
    let map = progress_map().lock().unwrap_or_else(|e| e.into_inner());
    map.get(component).cloned()
}

/// Reserve a component for a background install/update. Returns false while another
/// download or install for the same component is still running.
pub fn claim_install(component: &'static str, message: &str) -> bool {
    let mut map = progress_map().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(p) = map.get(component) {
        if matches!(
            p.phase,
            InstallPhase::Resolving | InstallPhase::Downloading | InstallPhase::Installing
        ) {
            return false;
        }
    }
    pause_flag(component).store(false, std::sync::atomic::Ordering::SeqCst);
    let mut fresh = empty_progress(component);
    fresh.phase = InstallPhase::Resolving;
    fresh.message = message.to_string();
    map.insert(component, fresh);
    true
}

/// Pause an engine/Tailscale download while it is in the download phase.
pub fn pause_install(component: &'static str) -> Option<InstallProgress> {
    let p = progress(component)?;
    if p.phase != InstallPhase::Downloading || !p.pausable || p.paused {
        return None;
    }
    pause_flag(component).store(true, std::sync::atomic::Ordering::SeqCst);
    update_progress(component, |p| {
        p.paused = true;
        p.speed_bps = 0;
    });
    progress(component)
}

/// Resume a paused engine/Tailscale download.
pub fn resume_install(component: &'static str) -> Option<InstallProgress> {
    let p = progress(component)?;
    if !p.paused {
        return None;
    }
    pause_flag(component).store(false, std::sync::atomic::Ordering::SeqCst);
    update_progress(component, |p| {
        p.paused = false;
    });
    progress(component)
}

/// Update the final message of a finished install (for example after the service was started).
pub fn set_done_message(component: &'static str, message: &str) {
    update_progress(component, |p| {
        if p.phase == InstallPhase::Done {
            p.message = message.to_string();
        }
    });
}

fn part_of(dest: &Path) -> PathBuf {
    let mut s = dest.as_os_str().to_os_string();
    s.push(".part");
    PathBuf::from(s)
}

fn file_len(path: &Path) -> u64 {
    std::fs::metadata(path).map(|m| m.len()).unwrap_or(0)
}

async fn download_one(component: &'static str, url: &str, dest: &Path) -> Result<(), String> {
    begin(component, InstallPhase::Downloading, "准备下载");
    update_progress(component, |p| {
        p.url = url.to_string();
        p.dest = dest.to_string_lossy().to_string();
        p.pausable = true;
        p.paused = false;
    });
    let pause = pause_flag(component);
    if let Some(parent) = dest.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let client = crate::downloads::proxied_client_builder("FineStar/0.1")
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(900))
        .build()
        .map_err(|e| format!("初始化下载失败：{e}"))?;
    let part = part_of(dest);
    let mut last_error = String::new();
    for attempt in 0..3u32 {
        let existing = file_len(&part);
        let mut req = client.get(url);
        if existing > 0 {
            req = req.header("range", format!("bytes={existing}-"));
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                last_error = format!("下载失败：{e}");
                if attempt < 2 {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    continue;
                }
                return Err(last_error);
            }
        };
        let status = resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
            let total = resp
                .headers()
                .get("content-range")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit('/').next())
                .and_then(|v| v.trim().parse::<u64>().ok())
                .unwrap_or(0);
            if existing > 0 && existing == total {
                let _ = tokio::fs::remove_file(dest).await;
                tokio::fs::rename(&part, dest).await.map_err(|e| format!("无法保存安装包：{e}"))?;
                update_progress(component, |p| {
                    p.downloaded = total;
                    p.total = Some(total);
                    p.percent = Some(100.0);
                    p.speed_bps = 0;
                    p.pausable = false;
                    p.paused = false;
                });
                return Ok(());
            }
            let _ = tokio::fs::remove_file(&part).await;
            last_error = "下载失败：HTTP 416".into();
            continue;
        }
        if !status.is_success() {
            return Err(format!("下载失败：HTTP {}", status.as_u16()));
        }
        let partial = status == reqwest::StatusCode::PARTIAL_CONTENT && existing > 0;
        let content_len = resp
            .headers()
            .get(reqwest::header::CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|n| *n > 0);
        let (mut downloaded, total) = if partial {
            (existing, content_len.map(|n| existing + n))
        } else {
            (0, content_len)
        };
        update_progress(component, |p| {
            p.phase = InstallPhase::Downloading;
            p.total = total;
            p.downloaded = downloaded;
            p.percent = total.map(|t| ((downloaded.min(t) as f64 / t as f64) * 100.0).min(100.0));
        });
        let mut file = match if partial {
            tokio::fs::OpenOptions::new().append(true).open(&part).await
        } else {
            tokio::fs::File::create(&part).await
        } {
            Ok(f) => f,
            Err(e) => return Err(format!("无法写入安装包：{e}")),
        };
        let mut stream = resp.bytes_stream();
        let mut last_tick = Instant::now();
        let mut last_bytes = downloaded;
        let mut speed: f64 = 0.0;
        let mut stream_error: Option<String> = None;
        let mut paused_logged = false;
        loop {
            if pause.load(std::sync::atomic::Ordering::SeqCst) {
                if !paused_logged {
                    paused_logged = true;
                    last_tick = Instant::now();
                    last_bytes = downloaded;
                    update_progress(component, |p| {
                        p.paused = true;
                        p.speed_bps = 0;
                    });
                }
                tokio::time::sleep(Duration::from_millis(120)).await;
                continue;
            } else if paused_logged {
                paused_logged = false;
                last_tick = Instant::now();
                last_bytes = downloaded;
                update_progress(component, |p| {
                    p.paused = false;
                });
            }
            let next = tokio::time::timeout(Duration::from_secs(30), stream.next()).await;
            let part_chunk = match next {
                Ok(Some(Ok(bytes))) => bytes,
                Ok(Some(Err(e))) => {
                    stream_error = Some(format!("下载中断：{e}"));
                    break;
                }
                Ok(None) => break,
                Err(_) => {
                    stream_error = Some("下载超时（30 秒无数据）".into());
                    break;
                }
            };
            if let Err(e) = file.write_all(&part_chunk).await {
                stream_error = Some(format!("无法写入安装包：{e}"));
                break;
            }
            downloaded += part_chunk.len() as u64;
            let elapsed = last_tick.elapsed().as_secs_f64();
            if elapsed >= 0.25 {
                let instant = downloaded.saturating_sub(last_bytes) as f64 / elapsed;
                speed = if speed <= 0.0 { instant } else { speed * 0.55 + instant * 0.45 };
                last_tick = Instant::now();
                last_bytes = downloaded;
                let speed_bps = speed.round() as u64;
                update_progress(component, |p| {
                    p.phase = InstallPhase::Downloading;
                    p.downloaded = downloaded;
                    p.total = total;
                    p.percent = total.map(|t| ((downloaded.min(t) as f64 / t as f64) * 100.0).min(100.0));
                    p.speed_bps = speed_bps;
                });
            }
        }
        let _ = file.flush().await;
        drop(file);
        if stream_error.is_none() {
            if let Some(t) = total {
                if downloaded < t {
                    stream_error = Some(format!("下载不完整：已下载 {downloaded} / {t} 字节"));
                }
            }
        }
        if let Some(err) = stream_error {
            last_error = err;
            if attempt < 2 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                continue;
            }
            return Err(last_error);
        }
        let _ = tokio::fs::remove_file(dest).await;
        tokio::fs::rename(&part, dest).await.map_err(|e| format!("无法保存安装包：{e}"))?;
        update_progress(component, |p| {
            p.downloaded = downloaded;
            p.total = Some(total.unwrap_or(downloaded));
            p.percent = Some(100.0);
            p.speed_bps = 0;
            p.pausable = false;
            p.paused = false;
        });
        return Ok(());
    }
    Err(if last_error.is_empty() { "下载失败".into() } else { last_error })
}

async fn download(component: &'static str, url: &str, dest: &Path) -> Result<(), String> {
    download_one(component, url, dest).await
}

/// Download a GitHub asset by trying the candidates from `github_url_candidates`
/// (GHSpeed mirror pool or explicit mirror first, direct URL last).
fn validate_script(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("无法读取脚本：{e}"))?;
    if bytes.is_empty() {
        return Err("脚本内容为空".into());
    }
    let text = String::from_utf8_lossy(&bytes);
    let lower = text.to_ascii_lowercase();
    if lower.contains("<!doctype") || lower.contains("<html") {
        return Err("下载到的是网页而不是安装脚本".into());
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_ascii_lowercase();
    if name.ends_with(".ps1") {
        if !lower.contains("strata") && !lower.contains("llama") && !lower.contains("install") {
            return Err("PowerShell 脚本内容无效".into());
        }
    } else if lower.starts_with("#!") || lower.contains("strata") {
        // looks like a shell script
    } else {
        return Err("Shell 脚本内容无效".into());
    }
    Ok(())
}

async fn download_github_candidates(
    component: &'static str,
    url: &str,
    github_mirror: &str,
    dest: &Path,
) -> Result<(), String> {
    let candidates = crate::accel::github_url_candidates(url, github_mirror);
    let mut errors = Vec::new();
    for candidate in &candidates {
        match download_one(component, candidate, dest).await {
            Ok(()) => match validate_script(dest) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    let _ = std::fs::remove_file(dest);
                    errors.push(format!("{candidate}：{e}"));
                }
            },
            Err(e) => errors.push(format!("{candidate}：{e}")),
        }
    }
    Err(errors.join("；"))
}

/// Parse the Windows archive size (bytes) from a Strata install manifest line like:
/// `windows-x86_64 0.1.82 strata-control-0.1.82-windows-x86_64.zip <sha256> 63794388`.
fn parse_windows_manifest_size(text: &str) -> Option<u64> {
    text.lines().find_map(|line| {
        let mut parts = line.split_whitespace();
        if parts.next()? != "windows-x86_64" {
            return None;
        }
        parts.nth(3)?.parse::<u64>().ok()
    })
}

/// Locate the `terminal.zip` that the Windows Strata installer script is downloading
/// into a fresh `strata-install-*` directory under the system temp folder.
fn find_strata_install_zip(started: SystemTime) -> Option<(PathBuf, Option<u64>)> {
    let entries = std::fs::read_dir(std::env::temp_dir()).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if !name.starts_with("strata-install-") {
            continue;
        }
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        if let Ok(modified) = entry.metadata().and_then(|m| m.modified()) {
            let stale = started
                .duration_since(modified)
                .map(|d| d > Duration::from_secs(3))
                .unwrap_or(false);
            if stale {
                continue;
            }
        }
        let zip = dir.join("terminal.zip");
        if let Ok(meta) = std::fs::metadata(&zip) {
            if meta.is_file() {
                let total = std::fs::read_to_string(dir.join("manifest.txt"))
                    .ok()
                    .and_then(|text| parse_windows_manifest_size(&text));
                return Some((zip, total));
            }
        }
    }
    None
}

/// The Windows installer script downloads the ~64 MB Terminal archive itself. Watch its
/// temp file so the UI shows real progress (bytes / total / speed) during that download.
async fn monitor_strata_windows_download(started: SystemTime) {
    let mut last_bytes = 0u64;
    let mut last_tick = Instant::now();
    let mut speed = 0.0f64;
    loop {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let Some((zip, total)) = find_strata_install_zip(started) else {
            continue;
        };
        let downloaded = std::fs::metadata(&zip).map(|m| m.len()).unwrap_or(0);
        let elapsed = last_tick.elapsed().as_secs_f64();
        if elapsed >= 0.3 {
            let instant = downloaded.saturating_sub(last_bytes) as f64 / elapsed;
            speed = if speed <= 0.0 { instant } else { speed * 0.55 + instant * 0.45 };
            last_tick = Instant::now();
            last_bytes = downloaded;
        }
        let finished = total.map(|t| t > 0 && downloaded >= t).unwrap_or(false);
        let speed_bps = speed.round() as u64;
        update_progress(COMPONENT_STRATA, |p| {
            p.dest = zip.to_string_lossy().to_string();
            p.downloaded = downloaded;
            p.total = total;
            p.pausable = false;
            p.paused = false;
            if finished {
                p.phase = InstallPhase::Installing;
                p.message = "正在校验并安装 Strata".into();
                p.speed_bps = 0;
                p.percent = Some(100.0);
            } else {
                p.phase = InstallPhase::Downloading;
                p.message = "正在下载 Strata".into();
                p.url = "https://github.com/Niko1221/Strata/releases/latest/download/install.ps1".into();
                p.speed_bps = speed_bps;
                p.percent = total
                    .filter(|t| *t > 0)
                    .map(|t| ((downloaded.min(t) as f64 / t as f64) * 100.0).min(100.0));
            }
        });
    }
}

async fn run_command(program: &str, args: &[&str], secs: u64) -> Result<Output, String> {
    run_command_env(program, args, &[], secs).await
}

async fn run_command_env(
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    secs: u64,
) -> Result<Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).envs(envs.iter().copied()).stdin(Stdio::null()).kill_on_drop(true);
    crate::downloads::apply_proxy_env(&mut cmd);
    crate::process::tokio_no_window(&mut cmd);
    match tokio::time::timeout(Duration::from_secs(secs), cmd.output()).await {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) => Err(format!("无法执行 {program}：{e}")),
        Err(_) => Err(format!("{program} 执行超时")),
    }
}

async fn run_script_streaming(
    component: &'static str,
    program: &str,
    args: &[&str],
    envs: &[(&str, &str)],
    secs: u64,
    message_prefix: &str,
) -> Result<Output, String> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .envs(envs.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    crate::downloads::apply_proxy_env(&mut cmd);
    crate::process::tokio_no_window(&mut cmd);
    let mut child = cmd.spawn().map_err(|e| format!("无法执行 {program}：{e}"))?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let mut out = String::new();
    let mut err = String::new();
    let read_all = async {
        let mut out_lines = stdout.map(|s| BufReader::new(s).lines());
        let mut err_lines = stderr.map(|s| BufReader::new(s).lines());
        loop {
            let line = tokio::select! {
                maybe = async { match out_lines.as_mut() { Some(r) => r.next_line().await, None => Ok(None) } } => {
                    (0u8, maybe)
                }
                maybe = async { match err_lines.as_mut() { Some(r) => r.next_line().await, None => Ok(None) } } => {
                    (1u8, maybe)
                }
            };
            match line {
                (0, Ok(Some(l))) => {
                    out.push_str(&l);
                    out.push('\n');
                    update_message(component, message_prefix, &l);
                }
                (1, Ok(Some(l))) => {
                    err.push_str(&l);
                    err.push('\n');
                    update_message(component, message_prefix, &l);
                }
                (0, Ok(None)) => {
                    out_lines = None;
                    if err_lines.is_none() {
                        break;
                    }
                }
                (1, Ok(None)) => {
                    err_lines = None;
                    if out_lines.is_none() {
                        break;
                    }
                }
                (_, Err(_)) => break,
                _ => break,
            }
        }
    };
    let status = match tokio::time::timeout(Duration::from_secs(secs), async {
        read_all.await;
        child.wait().await
    })
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Err(format!("{program} 执行失败：{e}")),
        Err(_) => {
            let _ = child.kill().await;
            return Err(format!("{program} 执行超时"));
        }
    };
    Ok(Output {
        status,
        stdout: out.into_bytes(),
        stderr: err.into_bytes(),
    })
}

fn update_message(component: &'static str, prefix: &str, line: &str) {
    let line = line.trim();
    if line.is_empty() {
        return;
    }
    let short: String = line.chars().take(120).collect();
    update_progress(component, |p| {
        p.phase = InstallPhase::Installing;
        p.message = format!("{prefix}：{short}");
        p.speed_bps = 0;
        p.pausable = false;
        p.paused = false;
    });
}

fn failure_text(out: &Output) -> String {
    let stderr = crate::process::decode_output(&out.stderr).trim().to_string();
    let stdout = crate::process::decode_output(&out.stdout).trim().to_string();
    let text = if !stderr.is_empty() { stderr } else { stdout };
    if text.is_empty() {
        return String::new();
    }
    let short: String = text.chars().take(400).collect();
    format!("：{short}")
}

/// Candidate URLs for a Tailscale package: the user's mirror first (when set), then the official site.
fn tailscale_url_candidates(official_url: &str, mirror: &str) -> Vec<String> {
    let mut out = Vec::new();
    let m = mirror.trim().trim_end_matches('/');
    if !m.is_empty() && (m.starts_with("http://") || m.starts_with("https://")) {
        if let Some(path) = official_url.strip_prefix("https://pkgs.tailscale.com") {
            out.push(format!("{m}{path}"));
        }
    }
    out.push(official_url.to_string());
    out
}

/// Reject an HTML error page saved as an installer file.
fn validate_installer_file(path: &Path) -> Result<(), String> {
    let len = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if len < 64 * 1024 {
        return Err(format!("安装包文件过小（{len} 字节），可能下载失败"));
    }
    let mut head = [0u8; 64];
    let n = std::fs::File::open(path)
        .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
        .unwrap_or(0);
    let text = String::from_utf8_lossy(&head[..n]).trim_start().to_ascii_lowercase();
    if text.starts_with("<!doctype") || text.starts_with("<html") || text.starts_with("<?xml") {
        return Err("下载到的是网页而不是安装包".into());
    }
    Ok(())
}

/// Download a Tailscale installer, trying the configured mirror then the official site.
async fn download_tailscale_package(
    official_url: &str,
    mirror: &str,
    dest: &Path,
) -> Result<(), String> {
    let candidates = tailscale_url_candidates(official_url, mirror);
    let mut errors = Vec::new();
    for candidate in &candidates {
        match download_one(COMPONENT_TAILSCALE, candidate, dest).await {
            Ok(()) => match validate_installer_file(dest) {
                Ok(()) => return Ok(()),
                Err(e) => {
                    let _ = std::fs::remove_file(dest);
                    let _ = std::fs::remove_file(part_of(dest));
                    errors.push(format!("{candidate}：{e}"));
                }
            },
            Err(e) => {
                let _ = std::fs::remove_file(part_of(dest));
                errors.push(format!("{candidate}：{e}"));
            }
        }
    }
    Err(if errors.is_empty() {
        "Tailscale 安装包下载失败".into()
    } else {
        format!("Tailscale 安装包下载失败：{}", errors.join("；"))
    })
}

pub async fn install_tailscale(mirror: &str, local_installer: &str) -> Result<String, String> {
    let result = if cfg!(target_os = "macos") {
        install_tailscale_macos(mirror, local_installer).await
    } else if cfg!(target_os = "windows") {
        install_tailscale_windows(mirror, local_installer).await
    } else if cfg!(target_os = "linux") {
        install_tailscale_linux().await
    } else {
        Err("当前系统不支持自动安装 Tailscale，请手动打开 https://tailscale.com/download".into())
    };
    finish(COMPONENT_TAILSCALE, &result);
    result
}

async fn install_tailscale_macos(mirror: &str, local_installer: &str) -> Result<String, String> {
    begin(COMPONENT_TAILSCALE, InstallPhase::Resolving, "准备 Tailscale 安装包");
    let local = local_installer.trim();
    let (pkg, downloaded) = if !local.is_empty() {
        let p = PathBuf::from(local);
        if !p.is_file() {
            return Err(format!("指定的本地安装包不存在：{}", p.display()));
        }
        (p, false)
    } else {
        let pkg = std::env::temp_dir().join("finestar-tailscale.pkg");
        download_tailscale_package(TAILSCALE_MAC_PKG, mirror, &pkg).await?;
        (pkg, true)
    };
    update_progress(COMPONENT_TAILSCALE, |p| {
        p.phase = InstallPhase::Installing;
        p.message = "正在安装 Tailscale".into();
        p.speed_bps = 0;
    });
    // Ask the running Tailscale menu app to quit before updating its bundle.
    let _ = run_command("osascript", &["-e", "tell application \"Tailscale\" to quit"], 15).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let path = pkg.to_string_lossy().replace('\'', "'\\''");
    let script = format!(
        "do shell script \"installer -pkg '{}' -target /\" with administrator privileges",
        path
    );
    let out = run_command("osascript", &["-e", &script], 900).await;
    if downloaded {
        let _ = std::fs::remove_file(&pkg);
    }
    let out = out?;
    if !out.status.success() {
        return Err(format!("Tailscale 安装失败{}", failure_text(&out)));
    }
    let _ = std::process::Command::new("open")
        .args(["-a", "Tailscale"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    Ok("Tailscale 已安装并启动，请在 Tailscale 中登录".into())
}

/// Look up the latest Windows version: official HEAD first, then the configured mirror, then the JSON index.
async fn tailscale_windows_version(mirror: &str) -> Option<String> {
    let client = crate::downloads::proxied_client_builder("FineStar/0.1")
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(15))
        .build()
        .ok()?;
    // A mirror may expose the versioned files but not the redirect, so official HEAD and JSON come first.
    let mut probes = vec![TAILSCALE_WIN_LATEST.to_string()];
    let m = mirror.trim().trim_end_matches('/');
    if !m.is_empty() && (m.starts_with("http://") || m.starts_with("https://")) {
        probes.push(format!("{m}/stable/tailscale-setup-latest.exe"));
    }
    for probe in probes {
        match client.head(&probe).send().await {
            Ok(resp) if resp.status().is_success() => {
                let final_url = resp.url().as_str().to_string();
                let file = final_url.rsplit('/').next().unwrap_or("");
                if let Some(found) = extract_version(file) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    latest_tailscale_version().await
}

async fn install_tailscale_windows(mirror: &str, local_installer: &str) -> Result<String, String> {
    begin(COMPONENT_TAILSCALE, InstallPhase::Resolving, "获取 Tailscale 最新版本");
    let local = local_installer.trim();
    let (dest, downloaded) = if !local.is_empty() {
        let p = PathBuf::from(local);
        if !p.is_file() {
            return Err(format!("指定的本地安装包不存在：{}", p.display()));
        }
        (p, false)
    } else {
        let ver = tailscale_windows_version(mirror)
            .await
            .ok_or_else(|| "无法获取 Tailscale 版本".to_string())?;
        let arch = match std::env::consts::ARCH {
            "x86_64" => "amd64",
            "aarch64" => "arm64",
            "x86" => "x86",
            _ => "amd64",
        };
        let url = format!("https://pkgs.tailscale.com/stable/tailscale-setup-{ver}-{arch}.msi");
        let dest = std::env::temp_dir().join(format!("finestar-tailscale-{ver}-{arch}.msi"));
        download_tailscale_package(&url, mirror, &dest).await?;
        (dest, true)
    };
    update_progress(COMPONENT_TAILSCALE, |p| {
        p.phase = InstallPhase::Installing;
        p.message = "正在安装 Tailscale".into();
        p.speed_bps = 0;
    });
    let is_exe = dest
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("exe"))
        .unwrap_or(false);
    let ps = if is_exe {
        format!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $p = Start-Process -FilePath \"{}\" -ArgumentList '/S' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            dest.display()
        )
    } else {
        format!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $p = Start-Process -FilePath msiexec.exe -ArgumentList '/i \"{}\" /qn /norestart' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
            dest.display()
        )
    };
    let out = run_command("powershell", &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps], 900).await;
    if downloaded {
        let _ = std::fs::remove_file(&dest);
    }
    let out = out?;
    let code = out.status.code().unwrap_or(-1);
    if code != 0 && code != 3010 {
        return Err(format!("Tailscale 安装失败（退出码 {code}）{}", failure_text(&out)));
    }
    Ok("Tailscale 已安装并启动，请在 Tailscale 中登录".into())
}

async fn install_tailscale_linux() -> Result<String, String> {
    let script = std::env::temp_dir().join("finestar-tailscale-install.sh");
    download(COMPONENT_TAILSCALE, TAILSCALE_LINUX_SH, &script).await?;
    update_progress(COMPONENT_TAILSCALE, |p| {
        p.phase = InstallPhase::Installing;
        p.message = "正在安装 Tailscale（需要管理员授权）".into();
        p.speed_bps = 0;
    });
    if !Path::new("/usr/bin/pkexec").exists() {
        let _ = std::fs::remove_file(&script);
        return Err("未找到 pkexec，无法弹出管理员授权。请手动运行：curl -fsSL https://tailscale.com/install.sh | sudo sh".into());
    }
    let script_path = script.to_string_lossy().to_string();
    let out = run_command("pkexec", &["sh", &script_path], 900).await;
    let _ = std::fs::remove_file(&script);
    let out = out?;
    if !out.status.success() {
        return Err(format!("Tailscale 安装失败{}", failure_text(&out)));
    }
    let _ = run_command("pkexec", &["systemctl", "enable", "--now", "tailscaled"], 60).await;
    Ok("Tailscale 已安装并启动，请运行 tailscale up 登录".into())
}

fn llama_asset(_version: &str) -> Option<&'static str> {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    match (os, arch) {
        ("macos", "aarch64") => Some("bin-macos-arm64.tar.gz"),
        ("macos", _) => Some("bin-macos-x64.tar.gz"),
        ("linux", "aarch64") => Some("bin-ubuntu-arm64.tar.gz"),
        ("linux", _) => Some("bin-ubuntu-x64.tar.gz"),
        ("windows", "aarch64") => Some("bin-win-cpu-arm64.zip"),
        ("windows", _) => Some("bin-win-cpu-x64.zip"),
        _ => None,
    }
}

async fn latest_llamacpp_tag(github_mirror: &str) -> Option<String> {
    let client = version_client()?;
    const API: &str = "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest";
    for candidate in crate::accel::github_url_candidates(API, github_mirror) {
        let Ok(resp) = client.get(&candidate).header("accept", "application/vnd.github+json").send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(body) = resp.text().await else { continue };
        let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&body) else { continue };
        if let Some(tag) = parsed.get("tag_name").and_then(|v| v.as_str()).map(|s| s.trim().to_string()) {
            if !tag.is_empty() {
                return Some(tag);
            }
        }
    }
    None
}

fn find_named(dir: &Path, name: &str, depth: usize) -> Option<PathBuf> {
    if depth > 4 || !dir.is_dir() {
        return None;
    }
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if entry.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
                return Some(path);
            }
        } else if path.is_dir() {
            if let Some(found) = find_named(&path, name, depth + 1) {
                return Some(found);
            }
        }
    }
    None
}

fn copy_tree_files(src: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| format!("无法创建 {}：{e}", dest.display()))?;
    let entries = std::fs::read_dir(src).map_err(|e| format!("无法读取 {}：{e}", src.display()))?;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let target = dest.join(&name);
        if path.is_dir() {
            copy_tree_files(&path, &target)?;
        } else if path.is_file() {
            let _ = std::fs::remove_file(&target);
            std::fs::copy(&path, &target).map_err(|e| format!("无法复制 {}：{e}", path.display()))?;
        }
    }
    Ok(())
}

pub async fn install_llamacpp(
    github_mirror: &str,
    data_dir: &Path,
    engines_dir: Option<&Path>,
) -> Result<String, String> {
    let result = install_llamacpp_inner(github_mirror, data_dir, engines_dir).await;
    finish(COMPONENT_LLAMA, &result);
    result
}

async fn install_llamacpp_inner(
    github_mirror: &str,
    data_dir: &Path,
    engines_dir: Option<&Path>,
) -> Result<String, String> {
    begin(COMPONENT_LLAMA, InstallPhase::Resolving, "获取 llama.cpp 最新版本");
    let tag = latest_llamacpp_tag(github_mirror)
        .await
        .ok_or_else(|| "无法获取 llama.cpp 最新版本，请检查网络或 GitHub 镜像设置".to_string())?;
    let suffix = llama_asset(&tag).ok_or_else(|| "当前系统暂无预编译的 llama.cpp 安装包".to_string())?;
    let asset = format!("llama-{tag}-{suffix}");
    let url = format!("https://github.com/ggml-org/llama.cpp/releases/download/{tag}/{asset}");
    let ext = if suffix.ends_with(".zip") { "zip" } else { "tar.gz" };
    let archive = std::env::temp_dir().join(format!("finestar-llama-{tag}.{ext}"));
    let candidates = crate::accel::github_url_candidates(&url, github_mirror);
    let mut errors = Vec::new();
    let mut downloaded = false;
    for candidate in &candidates {
        match download_one(COMPONENT_LLAMA, candidate, &archive).await {
            Ok(()) => {
                downloaded = true;
                break;
            }
            Err(e) => errors.push(format!("{candidate}：{e}")),
        }
    }
    if !downloaded {
        return Err(format!("下载 llama.cpp 失败：{}", errors.join("；")));
    }
    let dest = match engines_dir {
        Some(root) => root.join("llama"),
        None => data_dir.join("engines").join("llama"),
    };
    let _ = std::fs::remove_dir_all(&dest);
    std::fs::create_dir_all(&dest).map_err(|e| format!("无法创建 {}：{e}", dest.display()))?;
    update_progress(COMPONENT_LLAMA, |p| {
        p.phase = InstallPhase::Installing;
        p.message = "正在解压 llama.cpp".into();
        p.speed_bps = 0;
    });
    let archive_s = archive.to_string_lossy().to_string();
    let dest_s = dest.to_string_lossy().to_string();
    if ext == "zip" {
        let ps = format!(
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            archive_s.replace('\'', "''"),
            dest_s.replace('\'', "''")
        );
        let out = run_command("powershell", &["-NoProfile", "-Command", &ps], 600).await?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&archive);
            return Err(format!("解压 llama.cpp 失败{}", failure_text(&out)));
        }
    } else {
        let out = run_command("tar", &["-xzf", &archive_s, "-C", &dest_s], 600).await?;
        if !out.status.success() {
            let _ = std::fs::remove_file(&archive);
            return Err(format!("解压 llama.cpp 失败{}", failure_text(&out)));
        }
    }
    let _ = std::fs::remove_file(&archive);
    let bin_name = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };
    let bin = find_named(&dest, bin_name, 0).ok_or_else(|| "llama.cpp 安装包中未找到 llama-server".to_string())?;
    if let Some(parent) = bin.parent() {
        if parent != dest {
            copy_tree_files(parent, &dest)?;
        }
    }
    let final_bin = dest.join(bin_name);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&final_bin) {
            let mut perms = meta.permissions();
            perms.set_mode(0o755);
            let _ = std::fs::set_permissions(&final_bin, perms);
        }
    }
    Ok(format!("llama.cpp 已安装：{}", final_bin.display()))
}

pub async fn install_strata(github_mirror: &str, engines_dir: Option<&Path>) -> Result<String, String> {
    let result = install_strata_inner(github_mirror, engines_dir).await;
    finish(COMPONENT_STRATA, &result);
    result
}

fn strata_feeds(github_mirror: &str) -> Vec<String> {
    let direct = "https://github.com/Niko1221/Strata/releases/latest/download".to_string();
    let mut feeds: Vec<String> = Vec::new();
    for prefix in crate::accel::github_mirror_prefixes(github_mirror) {
        let p = prefix.trim().trim_end_matches('/');
        if p.is_empty() || p == "direct" {
            continue;
        }
        let feed = if p.ends_with("/releases/latest/download") {
            p.to_string()
        } else {
            format!("{p}/{direct}")
        };
        if !feeds.contains(&feed) {
            feeds.push(feed);
        }
    }
    if !feeds.contains(&direct) {
        feeds.push(direct);
    }
    feeds
}

async fn install_strata_inner(github_mirror: &str, engines_dir: Option<&Path>) -> Result<String, String> {
    begin(COMPONENT_STRATA, InstallPhase::Resolving, "获取 Strata 安装脚本");
    let feeds = strata_feeds(github_mirror);
    // The official installer honours STRATA_DATA_DIR (and STRATA_BIN_DIR on Unix),
    // so a custom engines folder keeps the whole Strata install there.
    let strata_data_dir = engines_dir.map(|root| root.join("strata").to_string_lossy().into_owned());
    let strata_bin_dir = engines_dir.map(|root| root.join("strata").join("bin").to_string_lossy().into_owned());
    if cfg!(target_os = "windows") {
        let script = std::env::temp_dir().join("finestar-strata-install.ps1");
        download_github_candidates(COMPONENT_STRATA, STRATA_INSTALL_PS1, github_mirror, &script).await?;
        update_progress(COMPONENT_STRATA, |p| {
            p.phase = InstallPhase::Installing;
            p.message = "正在安装 Strata".into();
            p.speed_bps = 0;
        });
        let script_path = script.to_string_lossy().replace('\'', "''");
        // Windows PowerShell 5.1 reads BOM-less files as ANSI (GBK on zh-CN) unless
        // told otherwise, and writes console output in the OEM code page. Force UTF-8
        // for both so Chinese text in the installer script is not garbled.
        let command = format!(
            "$p = $env:HTTPS_PROXY; if ($p) {{ [System.Net.WebRequest]::DefaultWebProxy = New-Object System.Net.WebProxy($p) }}; [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; & ([scriptblock]::Create((Get-Content -Raw -Encoding UTF8 -LiteralPath '{}')))",
            script_path
        );
        let started = SystemTime::now();
        let monitor = tokio::spawn(monitor_strata_windows_download(started));
        let mut last_error = String::new();
        for feed in &feeds {
            let mut envs: Vec<(&str, &str)> = vec![("STRATA_FEED", feed.as_str())];
            if let Some(dir) = strata_data_dir.as_deref() {
                envs.push(("STRATA_DATA_DIR", dir));
            }
            let out = run_command_env(
                "powershell",
                &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &command],
                &envs,
                1800,
            )
            .await;
            match out {
                Ok(out) if out.status.success() => {
                    monitor.abort();
                    let _ = std::fs::remove_file(&script);
                    return Ok("Strata 已安装并启动".into());
                }
                Ok(out) => last_error = format!("{}（源：{feed}）", failure_text(&out)),
                Err(e) => last_error = format!("{e}（源：{feed}）"),
            }
        }
        monitor.abort();
        let _ = std::fs::remove_file(&script);
        Err(format!("Strata 安装失败{last_error}"))
    } else if cfg!(target_os = "macos") || cfg!(target_os = "linux") {
        let script = std::env::temp_dir().join("finestar-strata-install.sh");
        download_github_candidates(COMPONENT_STRATA, STRATA_INSTALL_SH, github_mirror, &script).await?;
        update_progress(COMPONENT_STRATA, |p| {
            p.phase = InstallPhase::Installing;
            p.message = "正在安装 Strata".into();
            p.speed_bps = 0;
        });
        let script_path = script.to_string_lossy().to_string();
        let mut last_error = String::new();
        for feed in &feeds {
            let mut envs: Vec<(&str, &str)> = vec![("STRATA_FEED", feed.as_str())];
            if let Some(dir) = strata_data_dir.as_deref() {
                envs.push(("STRATA_DATA_DIR", dir));
            }
            if let Some(dir) = strata_bin_dir.as_deref() {
                envs.push(("STRATA_BIN_DIR", dir));
            }
            let out = run_script_streaming(
                COMPONENT_STRATA,
                "sh",
                &[&script_path],
                &envs,
                1800,
                "正在安装 Strata",
            )
            .await;
            match out {
                Ok(out) if out.status.success() => {
                    let _ = std::fs::remove_file(&script);
                    return Ok("Strata 已安装并启动".into());
                }
                Ok(out) => last_error = format!("{}（源：{feed}）", failure_text(&out)),
                Err(e) => last_error = format!("{e}（源：{feed}）"),
            }
        }
        let _ = std::fs::remove_file(&script);
        Err(format!("Strata 安装失败{last_error}"))
    } else {
        Err("当前系统不支持自动安装 Strata，请手动打开 https://github.com/Niko1221/Strata/releases/latest".into())
    }
}


#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ComponentUpdate {
    pub current: Option<String>,
    pub latest: Option<String>,
    pub update_available: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct UpdatesInfo {
    pub strata: ComponentUpdate,
    pub tailscale: ComponentUpdate,
}

pub fn extract_version(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i].is_ascii_digit() {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                i += 1;
            }
            let cand = text[start..i].trim_end_matches('.');
            if cand.contains('.')
                && cand.split('.').all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
            {
                return Some(cand.to_string());
            }
        } else {
            i += 1;
        }
    }
    None
}

fn version_parts(version: &str) -> Vec<u64> {
    extract_version(version)
        .unwrap_or_default()
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect()
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    let latest = version_parts(latest);
    let current = version_parts(current);
    if latest.is_empty() || current.is_empty() {
        return false;
    }
    let count = latest.len().max(current.len());
    for index in 0..count {
        match latest.get(index).copied().unwrap_or(0).cmp(&current.get(index).copied().unwrap_or(0)) {
            Ordering::Greater => return true,
            Ordering::Less => return false,
            Ordering::Equal => {}
        }
    }
    false
}

pub fn component_update(current: Option<String>, latest: Option<String>) -> ComponentUpdate {
    let current = current.as_deref().and_then(extract_version);
    let latest = latest.as_deref().and_then(extract_version);
    let update_available = match (&latest, &current) {
        (Some(latest), Some(current)) => is_newer(latest, current),
        _ => false,
    };
    ComponentUpdate { current, latest, update_available }
}

fn version_client() -> Option<reqwest::Client> {
    crate::downloads::proxied_client_builder("FineStar/0.1")
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .build()
        .ok()
}

pub async fn latest_tailscale_version() -> Option<String> {
    let client = version_client()?;
    let resp = client
        .get("https://pkgs.tailscale.com/stable/?mode=json")
        .header("accept", "application/json")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().await.ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&body).ok()?;
    parsed.get("Version").and_then(|v| v.as_str()).and_then(extract_version)
}

async fn fetch_latest_strata(client: &reqwest::Client, url: &str) -> Option<String> {
    let resp = client
        .get(url)
        .header("accept", "application/vnd.github+json")
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.text().await.ok()?;
    let parsed: serde_json::Value = serde_json::from_str(&body).ok()?;
    parsed.get("tag_name").and_then(|v| v.as_str()).and_then(extract_version)
}

pub async fn latest_strata_version(github_mirror: &str) -> Option<String> {
    const API: &str = "https://api.github.com/repos/Niko1221/Strata/releases/latest";
    let client = version_client()?;
    for candidate in crate::accel::github_url_candidates(API, github_mirror) {
        if let Some(version) = fetch_latest_strata(&client, &candidate).await {
            return Some(version);
        }
    }
    None
}

#[cfg(test)]
mod version_tests {
    use super::*;

    #[test]
    fn extracts_versions_from_cli_output() {
        assert_eq!(extract_version("strata 0.2.32"), Some("0.2.32".into()));
        assert_eq!(extract_version("v0.10.0"), Some("0.10.0".into()));
        assert_eq!(extract_version("1.104.4-t938213198-gd38c96d6a"), Some("1.104.4".into()));
        assert_eq!(extract_version("no version here"), None);
    }

    #[test]
    fn compares_semantic_versions() {
        assert!(is_newer("0.2.32", "0.2.9"));
        assert!(is_newer("1.106.6", "1.104.4"));
        assert!(!is_newer("1.104.4", "1.104.4"));
        assert!(!is_newer("1.100.0", "1.104.4"));
    }

    #[test]
    fn flags_update_only_when_both_versions_known() {
        let update = component_update(Some("strata 0.2.9".into()), Some("0.2.32".into()));
        assert_eq!(update.current.as_deref(), Some("0.2.9"));
        assert_eq!(update.latest.as_deref(), Some("0.2.32"));
        assert!(update.update_available);

        let unknown = component_update(None, Some("0.2.32".into()));
        assert!(!unknown.update_available);
    }

    #[test]
    fn parses_windows_manifest_size() {
        let manifest = "linux-x86_64 0.1.82 strata-control-0.1.82-linux-x86_64.tar.gz aaa 96800748\n\
windows-x86_64 0.1.82 strata-control-0.1.82-windows-x86_64.zip 31a75738cb7ec5e8c2d9c4a82d8bbfa553a66edc0e58296b18787b66cbb78fde 63794388\n";
        assert_eq!(parse_windows_manifest_size(manifest), Some(63794388));
        assert_eq!(parse_windows_manifest_size("linux-x86_64 1 2 3 4"), None);
    }

    #[test]
    fn claim_blocks_while_active_and_allows_after_finish() {
        const C: &str = "test-claim-guard";
        assert!(claim_install(C, "first"));
        assert!(!claim_install(C, "second"));
        assert_eq!(super::progress(C).map(|p| p.phase), Some(InstallPhase::Resolving));

        finish(C, &Ok("done".into()));
        assert_eq!(super::progress(C).map(|p| p.phase), Some(InstallPhase::Done));
        assert!(claim_install(C, "third"));

        finish(C, &Err("boom".into()));
        assert_eq!(super::progress(C).map(|p| p.phase), Some(InstallPhase::Failed));
        assert!(claim_install(C, "fourth"));

        finish(C, &Ok("installed".into()));
        set_done_message(C, "installed and started");
        assert_eq!(super::progress(C).map(|p| p.message), Some("installed and started".into()));
        finish(C, &Ok("fresh".into()));
    }

    #[test]
    fn install_urls_use_github_mirror_when_configured() {
        assert_eq!(
            crate::accel::github_url(STRATA_INSTALL_PS1, "https://gh-proxy.com"),
            "https://gh-proxy.com/https://github.com/Niko1221/Strata/releases/latest/download/install.ps1"
        );
        assert_eq!(
            crate::accel::github_url(STRATA_INSTALL_SH, "direct"),
            "https://github.com/Niko1221/Strata/releases/latest/download/install.sh"
        );
        let candidates = crate::accel::github_url_candidates(STRATA_INSTALL_SH, "ghspeed");
        assert_eq!(candidates.last().map(String::as_str), Some(STRATA_INSTALL_SH));
    }
}
