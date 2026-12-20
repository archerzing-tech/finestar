//! Portable app self-update.
//!
//! The app checks GitHub Releases for a newer version, downloads the
//! `*-windows-x64.zip` (or the matching platform) asset, extracts it and runs a
//! small helper script that swaps the running executable and `ui/` folder after
//! the app exits, then starts the new version again. This mirrors the updater
//! behaviour of the pure app, without requiring an installer or signing keys.

use crate::accel::github_url_candidates;
use crate::process::{decode_output, std_no_window};
use futures_util::StreamExt;
use serde::Serialize;
use serde_json::Value;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

const REPO_API: &str = "https://api.github.com/repos/archerzing-tech/finestar";
const REQUEST_TIMEOUT_SECS: u64 = 20;

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct UpdateProgress {
    /// idle | downloading | extracting | ready | failed
    pub phase: String,
    pub downloaded: u64,
    pub total: Option<u64>,
    pub error: Option<String>,
}

fn progress_slot() -> &'static Mutex<UpdateProgress> {
    static SLOT: OnceLock<Mutex<UpdateProgress>> = OnceLock::new();
    SLOT.get_or_init(|| {
        Mutex::new(UpdateProgress {
            phase: "idle".into(),
            ..Default::default()
        })
    })
}

pub fn progress() -> UpdateProgress {
    progress_slot()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
}

fn set_progress(phase: &str, downloaded: u64, total: Option<u64>, error: Option<String>) {
    let mut slot = progress_slot().lock().unwrap_or_else(|e| e.into_inner());
    *slot = UpdateProgress {
        phase: phase.into(),
        downloaded,
        total,
        error,
    };
}

#[derive(Debug, Clone, Serialize, Default, PartialEq)]
pub struct UpdateInfo {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub available: bool,
    pub notes: Option<String>,
    pub asset_name: Option<String>,
    pub asset_size: Option<u64>,
    pub asset_url: Option<String>,
    pub checked_at: String,
    pub error: Option<String>,
}

/// Parse `v1.2.3`, `1.2.3-beta` into comparable numeric parts. A pre-release
/// suffix sorts below the same numeric release.
pub fn parse_version(value: &str) -> Option<Vec<u64>> {
    let trimmed = value.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    if core.is_empty() {
        return None;
    }
    let mut parts = Vec::new();
    for part in core.split('.') {
        if part.is_empty() {
            return None;
        }
        parts.push(part.parse::<u64>().ok()?);
    }
    Some(parts)
}

fn is_prerelease(value: &str) -> bool {
    value.contains('-')
}

pub fn is_newer(latest: &str, current: &str) -> bool {
    let Some(latest_parts) = parse_version(latest) else {
        return false;
    };
    let Some(current_parts) = parse_version(current) else {
        return false;
    };
    let len = latest_parts.len().max(current_parts.len());
    for i in 0..len {
        let a = latest_parts.get(i).copied().unwrap_or(0);
        let b = current_parts.get(i).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    // Same numeric version: a stable release is newer than a pre-release.
    is_prerelease(current) && !is_prerelease(latest)
}

fn platform_asset_key() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows-x64"
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "macos-arm64"
        } else {
            "macos-x64"
        }
    } else {
        "linux-x64"
    }
}

fn pick_asset<'a>(assets: &'a [Value], key: &str) -> Option<&'a Value> {
    let stem = format!("-{key}");
    let installer = format!("{stem}-setup.exe");
    let exe = format!("{stem}.exe");
    let zip = format!("{stem}.zip");
    assets.iter().find(|a| {
        a.get("name").and_then(Value::as_str).is_some_and(|n| {
            n.ends_with(&installer) || n.ends_with(&exe) || n.ends_with(&zip)
        })
    })
}

fn release_asset(release: &Value) -> Option<&Value> {
    let assets = release.get("assets")?.as_array()?;
    pick_asset(assets, platform_asset_key())
}

fn github_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(REQUEST_TIMEOUT_SECS))
        .connect_timeout(Duration::from_secs(5))
        .user_agent("FineStar-Updater")
        .build()
        .map_err(|e| format!("无法创建网络客户端：{e}"))
}

fn local_time() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// Read the `latest.json` manifest published with each release through the
/// GitHub release download URL. This avoids the unauthenticated GitHub API
/// rate limit that shared IPs hit quickly.
async fn check_manifest(client: &reqwest::Client, github_mirror: &str) -> Option<UpdateInfo> {
    let manifest_url = "https://github.com/archerzing-tech/finestar/releases/latest/download/latest.json";
    for candidate in github_url_candidates(manifest_url, github_mirror) {
        let Ok(resp) = client.get(&candidate).send().await else {
            continue;
        };
        if !resp.status().is_success() {
            continue;
        }
        let Ok(text) = resp.text().await else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let Some(version) = manifest.get("version").and_then(Value::as_str) else {
            continue;
        };
        let mut info = UpdateInfo {
            current_version: crate::APP_VERSION.to_string(),
            latest_version: Some(version.trim_start_matches('v').to_string()),
            notes: manifest.get("notes").and_then(Value::as_str).map(str::to_string),
            checked_at: local_time(),
            ..Default::default()
        };
        let asset_key = platform_asset_key();
        let asset = manifest
            .get("assets")
            .and_then(|a| a.get(asset_key))
            .or_else(|| manifest.get("asset"));
        if let Some(asset) = asset {
            info.asset_name = asset.get("name").and_then(Value::as_str).map(str::to_string);
            info.asset_size = asset.get("size").and_then(Value::as_u64);
            info.asset_url = asset.get("url").and_then(Value::as_str).map(str::to_string);
        }
        let newer = is_newer(version, &info.current_version);
        info.available = newer && info.asset_url.is_some();
        if newer && info.asset_url.is_none() {
            info.error = Some("最新版本没有适用于本机的安装包".into());
        }
        return Some(info);
    }
    None
}

/// Ask GitHub for the latest release and compare it with `APP_VERSION`.
pub async fn check(github_mirror: &str) -> UpdateInfo {
    let mut info = UpdateInfo {
        current_version: crate::APP_VERSION.to_string(),
        checked_at: local_time(),
        ..Default::default()
    };
    let client = match github_client() {
        Ok(c) => c,
        Err(e) => {
            info.error = Some(e);
            return info;
        }
    };
    if let Some(manifest_info) = check_manifest(&client, github_mirror).await {
        return manifest_info;
    }
    let resp = client
        .get(format!("{REPO_API}/releases/latest"))
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await;
    let resp = match resp {
        Ok(r) => r,
        Err(e) => {
            info.error = Some(format!("检查更新失败：{e}"));
            return info;
        }
    };
    if !resp.status().is_success() {
        info.error = Some(format!("检查更新失败：HTTP {}", resp.status().as_u16()));
        return info;
    }
    let body = match resp.text().await {
        Ok(t) => t,
        Err(e) => {
            info.error = Some(format!("读取版本信息失败：{e}"));
            return info;
        }
    };
    let release: Value = match serde_json::from_str(&body) {
        Ok(v) => v,
        Err(e) => {
            info.error = Some(format!("解析版本信息失败：{e}"));
            return info;
        }
    };
    let Some(tag) = release.get("tag_name").and_then(Value::as_str) else {
        info.error = Some("版本信息缺少 tag_name".into());
        return info;
    };
    info.latest_version = Some(tag.trim_start_matches('v').to_string());
    info.notes = release.get("body").and_then(Value::as_str).map(str::to_string);
    if let Some(asset) = release_asset(&release) {
        info.asset_name = asset.get("name").and_then(Value::as_str).map(str::to_string);
        info.asset_size = asset.get("size").and_then(Value::as_u64);
        info.asset_url = asset
            .get("browser_download_url")
            .and_then(Value::as_str)
            .map(str::to_string);
    }
    info.available = is_newer(tag, &info.current_version) && info.asset_url.is_some();
    if is_newer(tag, &info.current_version) && info.asset_url.is_none() {
        info.error = Some("最新版本没有适用于本机的安装包".into());
    }
    info
}

async fn download_asset(url: &str, mirror: &str, dest: &Path, known_total: Option<u64>) -> Result<(), String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(8))
        .user_agent("FineStar-Updater")
        .build()
        .map_err(|e| format!("无法创建下载客户端：{e}"))?;
    let candidates = github_url_candidates(url, mirror);
    if candidates.is_empty() {
        return Err("没有可用的下载地址".into());
    }
    let mut downloaded: u64 = 0;
    let mut total = known_total;
    let mut last_error = String::new();
    set_progress("downloading", 0, total, None);
    // Retry across mirror candidates. A dropped or stalled stream keeps the
    // bytes already on disk and resumes with a Range request on the next try.
    for attempt in 0..8usize {
        let candidate = &candidates[attempt % candidates.len()];
        let mut req = client.get(candidate);
        if downloaded > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={downloaded}-"));
        }
        let resp = match req.send().await {
            Ok(r) => r,
            Err(e) => {
                last_error = e.to_string();
                continue;
            }
        };
        let status = resp.status().as_u16();
        if status != 200 && status != 206 {
            last_error = format!("HTTP {status}");
            continue;
        }
        if status == 200 && downloaded > 0 {
            // Server ignored the Range header; start over.
            downloaded = 0;
        }
        if status == 200 {
            total = resp.content_length().or(known_total);
        } else if let Some(len) = resp.content_length() {
            total = Some(downloaded + len);
        }
        let append = status == 206;
        let mut file = match std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(dest)
        {
            Ok(f) => f,
            Err(e) => return Err(format!("写入安装包失败：{e}")),
        };
        let mut stream = resp.bytes_stream();
        let mut interrupted = false;
        loop {
            match tokio::time::timeout(Duration::from_secs(25), stream.next()).await {
                Ok(Some(Ok(chunk))) => {
                    if let Err(e) = file.write_all(&chunk) {
                        return Err(format!("写入安装包失败：{e}"));
                    }
                    downloaded += chunk.len() as u64;
                    set_progress("downloading", downloaded, total, None);
                }
                Ok(Some(Err(e))) => {
                    last_error = format!("读取安装包失败：{e}");
                    interrupted = true;
                    break;
                }
                Ok(None) => break,
                Err(_) => {
                    last_error = "下载超时".into();
                    interrupted = true;
                    break;
                }
            }
        }
        if !interrupted {
            if let Some(expected) = known_total {
                if downloaded < expected {
                    last_error = format!("下载不完整：{downloaded}/{expected}");
                    continue;
                }
            }
            return Ok(());
        }
        set_progress("downloading", downloaded, total, None);
    }
    Err(format!("下载安装包失败：{last_error}"))
}

fn extract_zip(zip: &Path, dest: &Path) -> Result<(), String> {
    std::fs::create_dir_all(dest).map_err(|e| format!("无法创建解压目录：{e}"))?;
    #[cfg(windows)]
    {
        let script = format!(
            "Expand-Archive -LiteralPath '{}' -DestinationPath '{}' -Force",
            zip.display().to_string().replace('\'', "''"),
            dest.display().to_string().replace('\'', "''")
        );
        let mut cmd = std::process::Command::new("powershell.exe");
        cmd.args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::piped());
        std_no_window(&mut cmd);
        let out = cmd.output().map_err(|e| format!("无法解压安装包：{e}"))?;
        if !out.status.success() {
            return Err(format!(
                "解压安装包失败：{}",
                decode_output(&out.stderr).trim()
            ));
        }
        return Ok(());
    }
    #[cfg(not(windows))]
    {
        let out = std::process::Command::new("unzip")
            .args(["-o", "-q"])
            .arg(zip)
            .arg("-d")
            .arg(dest)
            .output()
            .map_err(|e| format!("无法解压安装包：{e}"))?;
        if !out.status.success() {
            return Err(format!("解压安装包失败：{}", decode_output(&out.stderr).trim()));
        }
        Ok(())
    }
}

fn find_extracted_root(staging: &Path) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "finestar-desktop.exe" } else { "finestar-desktop" };
    let direct = staging.join(exe);
    if direct.exists() {
        return Some(staging.to_path_buf());
    }
    let entries = std::fs::read_dir(staging).ok()?;
    for entry in entries.flatten() {
        if entry.path().join(exe).exists() {
            return Some(entry.path());
        }
    }
    None
}

pub struct StagedUpdate {
    /// Extracted folder root, or the downloaded installer executable.
    pub path: PathBuf,
    /// True when `path` is a Windows installer (`.exe`) instead of a zip folder.
    pub installer: bool,
}

/// Download the new release into `<data_dir>/updates`. Windows installers are
/// kept as `setup.exe`; portable zips are extracted into `staged/`.
pub async fn stage(info: &UpdateInfo, data_dir: &Path, github_mirror: &str) -> Result<StagedUpdate, String> {
    let Some(url) = info.asset_url.as_deref() else {
        return Err("没有可下载的安装包".into());
    };
    let base = data_dir.join("updates");
    let staging = base.join("staged");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&base).map_err(|e| format!("无法创建更新目录：{e}"))?;
    let total = info.asset_size;
    let path_only = url.split(['?', '#']).next().unwrap_or(url);
    let is_installer = path_only.to_ascii_lowercase().ends_with(".exe");
    if is_installer {
        let setup = base.join("setup.exe");
        let _ = std::fs::remove_file(&setup);
        download_asset(url, github_mirror, &setup, total).await?;
        return Ok(StagedUpdate {
            path: setup,
            installer: true,
        });
    }
    let zip = base.join("download.zip");
    download_asset(url, github_mirror, &zip, total).await?;
    set_progress("extracting", total.unwrap_or(0), total, None);
    extract_zip(&zip, &staging)?;
    let _ = std::fs::remove_file(&zip);
    let root = find_extracted_root(&staging)
        .ok_or_else(|| "安装包里没有找到 FineStar 程序".to_string())?;
    Ok(StagedUpdate {
        path: root,
        installer: false,
    })
}

/// Start a helper that waits for this process to exit, installs or replaces the
/// program files, then launches the new version.
pub fn spawn_apply(install_dir: &Path, staged: &StagedUpdate) -> Result<(), String> {
    let pid = std::process::id();
    let exe = install_dir.join(if cfg!(windows) {
        "finestar-desktop.exe"
    } else {
        "finestar-desktop"
    });
    #[cfg(windows)]
    {
        let script_path = std::env::temp_dir().join(format!("finestar-update-{pid}.cmd"));
        let apply = if staged.installer {
            format!(
                "\"{setup}\" /S\r\nstart \"\" \"{exe}\"\r\ndel /Q \"{setup}\"\r\n",
                setup = staged.path.display(),
                exe = exe.display()
            )
        } else {
            format!(
                "xcopy \"{staged}\\*\" \"{install}\\\" /E /Y /I >nul\r\nstart \"\" \"{exe}\"\r\nrmdir /S /Q \"{staged}\"\r\n",
                staged = staged.path.display(),
                install = install_dir.display(),
                exe = exe.display()
            )
        };
        let script = format!(
            "@echo off\r\nsetlocal\r\n:wait\r\ntasklist /FI \"PID eq {pid}\" 2>nul | findstr /C:\"{pid}\" >nul\r\nif not errorlevel 1 (\r\n  timeout /t 1 /nobreak >nul\r\n  goto wait\r\n)\r\n{apply}del \"%~f0\"\r\n"
        );
        std::fs::write(&script_path, script).map_err(|e| format!("无法写入更新脚本：{e}"))?;
        let mut cmd = std::process::Command::new("cmd.exe");
        cmd.args(["/C", "start", "", "/MIN"])
            .arg(&script_path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        std_no_window(&mut cmd);
        cmd.spawn().map_err(|e| format!("无法启动更新脚本：{e}"))?;
        Ok(())
    }
    #[cfg(not(windows))]
    {
        if staged.installer {
            return Err("此更新包不支持当前系统".into());
        }
        let script_path = std::env::temp_dir().join(format!("finestar-update-{pid}.sh"));
        let script = format!(
            "#!/bin/sh\nwhile kill -0 {pid} 2>/dev/null; do sleep 1; done\ncp -R \"{staged}/.\" \"{install}/\"\nrm -rf \"{staged}\"\nopen \"{exe}\" 2>/dev/null || \"{exe}\" &\nrm -f \"$0\"\n",
            staged = staged.path.display(),
            install = install_dir.display(),
            exe = exe.display()
        );
        std::fs::write(&script_path, script).map_err(|e| format!("无法写入更新脚本：{e}"))?;
        let mut cmd = std::process::Command::new("/bin/sh");
        cmd.arg(&script_path)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        cmd.spawn().map_err(|e| format!("无法启动更新脚本：{e}"))?;
        Ok(())
    }
}

/// Start the update in the background. Progress is exposed with [`progress`].
pub fn start_apply(info: UpdateInfo, data_dir: PathBuf, github_mirror: String) -> Result<(), String> {
    {
        let slot = progress_slot().lock().unwrap_or_else(|e| e.into_inner());
        if matches!(slot.phase.as_str(), "downloading" | "extracting" | "ready") {
            return Err("更新已在进行中".into());
        }
    }
    set_progress("downloading", 0, info.asset_size, None);
    tokio::spawn(async move {
        let staged = match stage(&info, &data_dir, &github_mirror).await {
            Ok(p) => p,
            Err(e) => {
                set_progress("failed", 0, info.asset_size, Some(e));
                return;
            }
        };
        let install_dir = match install_dir() {
            Ok(p) => p,
            Err(e) => {
                set_progress("failed", 0, info.asset_size, Some(e));
                return;
            }
        };
        if let Err(e) = spawn_apply(&install_dir, &staged) {
            set_progress("failed", 0, info.asset_size, Some(e));
            return;
        }
        set_progress("ready", info.asset_size.unwrap_or(0), info.asset_size, None);
    });
    Ok(())
}

/// Folder that contains the running executable. This is the portable install
/// folder that an update replaces.
pub fn install_dir() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("无法定位程序路径：{e}"))?;
    exe.parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| "无法定位安装目录".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(is_newer("v0.2.2", "0.2.1"));
        assert!(is_newer("v0.3.0", "0.2.9"));
        assert!(!is_newer("v0.2.1", "0.2.1"));
        assert!(!is_newer("v0.2.0", "0.2.1"));
        assert!(is_newer("v0.2.1", "0.2.1-beta"));
        assert!(!is_newer("not-a-version", "0.2.1"));
    }

    #[test]
    fn picks_platform_asset() {
        let assets = vec![
            serde_json::json!({"name": "finestar-v0.2.2-macos-arm64.zip"}),
            serde_json::json!({"name": "finestar-v0.2.2-windows-x64.zip"}),
        ];
        let picked = pick_asset(&assets, "windows-x64").unwrap();
        assert_eq!(
            picked.get("name").and_then(Value::as_str),
            Some("finestar-v0.2.2-windows-x64.zip")
        );
        assert!(pick_asset(&assets, "linux-x64").is_none());
        let setup_assets = vec![serde_json::json!({"name": "finestar-v0.2.8-windows-x64-setup.exe"})];
        let setup = pick_asset(&setup_assets, "windows-x64").unwrap();
        assert_eq!(
            setup.get("name").and_then(Value::as_str),
            Some("finestar-v0.2.8-windows-x64-setup.exe")
        );
    }
}
