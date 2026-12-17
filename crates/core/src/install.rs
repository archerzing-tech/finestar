use futures_util::StreamExt;
use serde::Serialize;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime};
use tokio::io::AsyncWriteExt;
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
}

fn progress_map() -> &'static Mutex<HashMap<&'static str, InstallProgress>> {
    static MAP: OnceLock<Mutex<HashMap<&'static str, InstallProgress>>> = OnceLock::new();
    MAP.get_or_init(|| Mutex::new(HashMap::new()))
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
            p.error = None;
            p.message = message.clone();
            if p.total.is_some() {
                p.percent = Some(100.0);
            }
        }
        Err(e) => {
            p.phase = InstallPhase::Failed;
            p.speed_bps = 0;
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
    let mut fresh = empty_progress(component);
    fresh.phase = InstallPhase::Resolving;
    fresh.message = message.to_string();
    map.insert(component, fresh);
    true
}

/// Update the final message of a finished install (for example after the service was started).
pub fn set_done_message(component: &'static str, message: &str) {
    update_progress(component, |p| {
        if p.phase == InstallPhase::Done {
            p.message = message.to_string();
        }
    });
}

async fn download_one(component: &'static str, url: &str, dest: &Path) -> Result<(), String> {
    begin(component, InstallPhase::Downloading, "准备下载");
    update_progress(component, |p| {
        p.url = url.to_string();
        p.dest = dest.to_string_lossy().to_string();
    });
    let client = reqwest::Client::builder()
        .user_agent("FineStar/0.1")
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(900))
        .build()
        .map_err(|e| format!("初始化下载失败：{e}"))?;
    let resp = client.get(url).send().await.map_err(|e| format!("下载失败：{e}"))?;
    if !resp.status().is_success() {
        return Err(format!("下载失败：HTTP {}", resp.status().as_u16()));
    }
    let total = resp
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.trim().parse::<u64>().ok())
        .or_else(|| resp.content_length())
        .filter(|n| *n > 0);
    update_progress(component, |p| {
        p.phase = InstallPhase::Downloading;
        p.total = total;
        p.downloaded = 0;
        p.percent = total.map(|_| 0.0);
    });
    if let Some(parent) = dest.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let mut file = tokio::fs::File::create(dest).await.map_err(|e| format!("无法写入安装包：{e}"))?;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_tick = Instant::now();
    let mut last_bytes: u64 = 0;
    let mut speed: f64 = 0.0;
    while let Some(part) = stream.next().await {
        let part = part.map_err(|e| format!("下载中断：{e}"))?;
        file.write_all(&part).await.map_err(|e| format!("无法写入安装包：{e}"))?;
        downloaded += part.len() as u64;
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
    file.flush().await.map_err(|e| format!("无法写入安装包：{e}"))?;
    update_progress(component, |p| {
        p.downloaded = downloaded;
        if total.is_none() {
            p.total = Some(downloaded);
        }
        p.percent = Some(100.0);
        p.speed_bps = 0;
    });
    Ok(())
}

async fn download(component: &'static str, url: &str, dest: &Path) -> Result<(), String> {
    download_one(component, url, dest).await
}

/// Download a GitHub asset by trying the candidates from `github_url_candidates`
/// (GHSpeed mirror pool or explicit mirror first, direct URL last).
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
            Ok(()) => return Ok(()),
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
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null()).kill_on_drop(true);
    crate::process::tokio_no_window(&mut cmd);
    match tokio::time::timeout(Duration::from_secs(secs), cmd.output()).await {
        Ok(Ok(out)) => Ok(out),
        Ok(Err(e)) => Err(format!("无法执行 {program}：{e}")),
        Err(_) => Err(format!("{program} 执行超时")),
    }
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

pub async fn install_tailscale() -> Result<String, String> {
    let result = if cfg!(target_os = "macos") {
        install_tailscale_macos().await
    } else if cfg!(target_os = "windows") {
        install_tailscale_windows().await
    } else if cfg!(target_os = "linux") {
        install_tailscale_linux().await
    } else {
        Err("当前系统不支持自动安装 Tailscale，请手动打开 https://tailscale.com/download".into())
    };
    finish(COMPONENT_TAILSCALE, &result);
    result
}

async fn install_tailscale_macos() -> Result<String, String> {
    let pkg = std::env::temp_dir().join("finestar-tailscale.pkg");
    download(COMPONENT_TAILSCALE, TAILSCALE_MAC_PKG, &pkg).await?;
    update_progress(COMPONENT_TAILSCALE, |p| {
        p.phase = InstallPhase::Installing;
        p.message = "正在安装 Tailscale".into();
        p.speed_bps = 0;
    });
    let path = pkg.to_string_lossy().replace('\'', "'\\''");
    let script = format!(
        "do shell script \"installer -pkg '{}' -target /\" with administrator privileges",
        path
    );
    let out = run_command("osascript", &["-e", &script], 900).await;
    let _ = std::fs::remove_file(&pkg);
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

async fn install_tailscale_windows() -> Result<String, String> {
    begin(COMPONENT_TAILSCALE, InstallPhase::Resolving, "获取 Tailscale 最新版本");
    let client = reqwest::Client::builder()
        .user_agent("FineStar/0.1")
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| format!("初始化下载失败：{e}"))?;
    let resp = client
        .head(TAILSCALE_WIN_LATEST)
        .send()
        .await
        .map_err(|e| format!("获取 Tailscale 版本失败：{e}"))?;
    let final_url = resp.url().as_str().to_string();
    let file = final_url.rsplit('/').next().unwrap_or("");
    let ver = file.trim_start_matches("tailscale-setup-").trim_end_matches(".exe");
    if ver.is_empty() {
        return Err("无法获取 Tailscale 版本".into());
    }
    let arch = match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "amd64",
    };
    let url = format!("https://pkgs.tailscale.com/stable/tailscale-setup-{ver}-{arch}.msi");
    let dest = std::env::temp_dir().join(format!("finestar-tailscale-{ver}.msi"));
    download(COMPONENT_TAILSCALE, &url, &dest).await?;
    update_progress(COMPONENT_TAILSCALE, |p| {
        p.phase = InstallPhase::Installing;
        p.message = "正在安装 Tailscale".into();
        p.speed_bps = 0;
    });
    let ps = format!(
        "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; $p = Start-Process -FilePath msiexec.exe -ArgumentList '/i \"{}\" /qn /norestart' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
        dest.display()
    );
    let out = run_command("powershell", &["-NoProfile", "-WindowStyle", "Hidden", "-Command", &ps], 900).await;
    let _ = std::fs::remove_file(&dest);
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

pub async fn install_strata(github_mirror: &str) -> Result<String, String> {
    let result = install_strata_inner(github_mirror).await;
    finish(COMPONENT_STRATA, &result);
    result
}

async fn install_strata_inner(github_mirror: &str) -> Result<String, String> {
    begin(COMPONENT_STRATA, InstallPhase::Resolving, "获取 Strata 安装脚本");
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
            "[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; & ([scriptblock]::Create((Get-Content -Raw -Encoding UTF8 -LiteralPath '{}')))",
            script_path
        );
        let started = SystemTime::now();
        let monitor = tokio::spawn(monitor_strata_windows_download(started));
        let out = run_command(
            "powershell",
            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &command],
            900,
        )
        .await;
        monitor.abort();
        let _ = std::fs::remove_file(&script);
        let out = out?;
        if !out.status.success() {
            return Err(format!("Strata 安装失败{}", failure_text(&out)));
        }
        Ok("Strata 已安装并启动".into())
    } else if cfg!(target_os = "macos") || cfg!(target_os = "linux") {
        let script = std::env::temp_dir().join("finestar-strata-install.sh");
        download_github_candidates(COMPONENT_STRATA, STRATA_INSTALL_SH, github_mirror, &script).await?;
        update_progress(COMPONENT_STRATA, |p| {
            p.phase = InstallPhase::Installing;
            p.message = "正在安装 Strata".into();
            p.speed_bps = 0;
        });
        let script_path = script.to_string_lossy().to_string();
        let out = run_command("sh", &[&script_path], 900).await;
        let _ = std::fs::remove_file(&script);
        let out = out?;
        if !out.status.success() {
            return Err(format!("Strata 安装失败{}", failure_text(&out)));
        }
        Ok("Strata 已安装并启动".into())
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
    reqwest::Client::builder()
        .user_agent("FineStar/0.1")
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
