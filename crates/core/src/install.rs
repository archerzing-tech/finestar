use futures_util::StreamExt;
use serde::Serialize;
use std::cmp::Ordering;
use std::path::Path;
use std::process::{Output, Stdio};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const TAILSCALE_MAC_PKG: &str = "https://pkgs.tailscale.com/stable/Tailscale-latest-macos.pkg";
const TAILSCALE_WIN_LATEST: &str = "https://pkgs.tailscale.com/stable/tailscale-setup-latest.exe";
const TAILSCALE_LINUX_SH: &str = "https://tailscale.com/install.sh";
const STRATA_INSTALL_SH: &str = "https://github.com/Niko1221/Strata/releases/latest/download/install.sh";
const STRATA_INSTALL_PS1: &str = "https://github.com/Niko1221/Strata/releases/latest/download/install.ps1";

async fn download(url: &str, dest: &Path) -> Result<(), String> {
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
    if let Some(parent) = dest.parent() {
        let _ = tokio::fs::create_dir_all(parent).await;
    }
    let mut file = tokio::fs::File::create(dest).await.map_err(|e| format!("无法写入安装包：{e}"))?;
    let mut stream = resp.bytes_stream();
    while let Some(part) = stream.next().await {
        let part = part.map_err(|e| format!("下载中断：{e}"))?;
        file.write_all(&part).await.map_err(|e| format!("无法写入安装包：{e}"))?;
    }
    file.flush().await.map_err(|e| format!("无法写入安装包：{e}"))?;
    Ok(())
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
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
    let text = if !stderr.is_empty() { stderr } else { stdout };
    if text.is_empty() {
        return String::new();
    }
    let short: String = text.chars().take(400).collect();
    format!("：{short}")
}

pub async fn install_tailscale() -> Result<String, String> {
    if cfg!(target_os = "macos") {
        install_tailscale_macos().await
    } else if cfg!(target_os = "windows") {
        install_tailscale_windows().await
    } else if cfg!(target_os = "linux") {
        install_tailscale_linux().await
    } else {
        Err("当前系统不支持自动安装 Tailscale，请手动打开 https://tailscale.com/download".into())
    }
}

async fn install_tailscale_macos() -> Result<String, String> {
    let pkg = std::env::temp_dir().join("finestar-tailscale.pkg");
    download(TAILSCALE_MAC_PKG, &pkg).await?;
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
    download(&url, &dest).await?;
    let ps = format!(
        "$p = Start-Process -FilePath msiexec.exe -ArgumentList '/i \"{}\" /qn /norestart' -Verb RunAs -Wait -PassThru; exit $p.ExitCode",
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
    download(TAILSCALE_LINUX_SH, &script).await?;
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

pub async fn install_strata() -> Result<String, String> {
    if cfg!(target_os = "windows") {
        let script = format!(
            "irm -TimeoutSec 120 {} | iex",
            STRATA_INSTALL_PS1
        );
        let out = run_command(
            "powershell",
            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &script],
            900,
        )
        .await?;
        if !out.status.success() {
            return Err(format!("Strata 安装失败{}", failure_text(&out)));
        }
        Ok("Strata 已安装并启动".into())
    } else if cfg!(target_os = "macos") || cfg!(target_os = "linux") {
        let script = std::env::temp_dir().join("finestar-strata-install.sh");
        download(STRATA_INSTALL_SH, &script).await?;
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

pub async fn latest_strata_version() -> Option<String> {
    let client = version_client()?;
    let resp = client
        .get("https://api.github.com/repos/Niko1221/Strata/releases/latest")
        .header("accept", "application/vnd.github+json")
        .send()
        .await
        .ok()?;
    if resp.status().is_success() {
        if let Ok(body) = resp.text().await {
            if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&body) {
                if let Some(version) = parsed.get("tag_name").and_then(|v| v.as_str()).and_then(extract_version) {
                    return Some(version);
                }
            }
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
}
