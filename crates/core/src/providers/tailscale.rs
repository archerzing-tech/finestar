use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;
use tokio::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct TailscaleStatus {
    pub installed: bool,
    pub running: bool,
    pub logged_in: bool,
    pub dns_name: Option<String>,
    pub ipv4: Option<String>,
    pub version: Option<String>,
    pub detail: Option<String>,
}

impl TailscaleStatus {
    pub fn ready(&self) -> bool {
        self.installed && self.running && self.logged_in && self.dns_name.is_some()
    }
}

pub struct TailscaleProvider {
    pub bin: String,
}

fn resolve_bin(bin: &str) -> String {
    if bin.contains('/') || bin.contains('\\') {
        return bin.to_string();
    }
    let mut candidates: Vec<std::path::PathBuf> = Vec::new();
    if cfg!(target_os = "macos") {
        candidates.push(std::path::PathBuf::from("/usr/local/bin").join(bin));
        candidates.push(std::path::PathBuf::from("/opt/homebrew/bin").join(bin));
        candidates.push(std::path::PathBuf::from("/Applications/Tailscale.app/Contents/MacOS").join(if bin == "tailscale" { "Tailscale" } else { bin }));
    }
    if cfg!(target_os = "windows") {
        let exe = if bin.ends_with(".exe") { bin.to_string() } else { format!("{bin}.exe") };
        for base in ["ProgramFiles", "ProgramFiles(x86)"] {
            if let Ok(dir) = std::env::var(base) {
                candidates.push(std::path::PathBuf::from(dir).join("Tailscale").join(&exe));
            }
        }
    }
    if cfg!(target_os = "linux") {
        candidates.push(std::path::PathBuf::from("/usr/bin").join(bin));
        candidates.push(std::path::PathBuf::from("/usr/local/bin").join(bin));
    }
    candidates
        .into_iter()
        .find(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| bin.to_string())
}

impl TailscaleProvider {
    pub fn new(bin: impl Into<String>) -> Self {
        Self { bin: bin.into() }
    }

    async fn cli_version(&self) -> Option<String> {
        let out = self.run(&["version"]).await.ok()?;
        if !out.status.success() {
            return None;
        }
        crate::install::extract_version(&crate::process::decode_output(&out.stdout))
    }

    async fn run(&self, args: &[&str]) -> Result<std::process::Output, String> {
        let mut cmd = Command::new(resolve_bin(&self.bin));
        cmd.args(args).kill_on_drop(true);
        crate::process::tokio_no_window(&mut cmd);
        tokio::time::timeout(Duration::from_secs(6), cmd.output())
            .await
            .map_err(|_| format!("{} {} 超时", self.bin, args.first().copied().unwrap_or("")))?
            .map_err(|e| format!("无法执行 {}：{e}", self.bin))
    }

    pub async fn status(&self) -> TailscaleStatus {
        let out = match self.run(&["status", "--json"]).await {
            Ok(o) => o,
            Err(e) => {
                return TailscaleStatus {
                    detail: Some(if e.contains("No such file") || e.contains("os error 2") {
                        "Tailscale 未安装".into()
                    } else {
                        e
                    }),
                    ..Default::default()
                };
            }
        };
        if !out.status.success() {
            let stderr = crate::process::decode_output(&out.stderr).trim().to_string();
            return TailscaleStatus {
                installed: true,
                version: self.cli_version().await,
                detail: Some(if stderr.is_empty() { "Tailscale 未运行或未登录".into() } else { stderr }),
                ..Default::default()
            };
        }
        let parsed: Value = match serde_json::from_slice(&out.stdout) {
            Ok(v) => v,
            Err(e) => {
                return TailscaleStatus {
                    installed: true,
                    detail: Some(format!("无法解析 tailscale status 输出：{e}")),
                    ..Default::default()
                };
            }
        };
        let backend = parsed.get("BackendState").and_then(Value::as_str).unwrap_or("");
        let running = backend == "Running";
        let dns = parsed
            .get("Self")
            .and_then(|s| s.get("DNSName"))
            .and_then(Value::as_str)
            .map(|d| d.trim_end_matches('.').to_string())
            .filter(|d| !d.is_empty());
        let version = parsed
            .get("Version")
            .and_then(Value::as_str)
            .and_then(crate::install::extract_version);
        let ipv4 = parsed
            .get("Self")
            .and_then(|s| s.get("TailscaleIPs"))
            .and_then(Value::as_array)
            .and_then(|ips| ips.iter().filter_map(Value::as_str).find(|ip| ip.starts_with("100.")))
            .map(String::from);
        TailscaleStatus {
            installed: true,
            running,
            logged_in: running && dns.is_some(),
            dns_name: dns,
            ipv4,
            version,
            detail: if running { None } else { Some(format!("Tailscale 状态：{}", if backend.is_empty() { "Unknown" } else { backend })) },
        }
    }

    pub async fn serve_on(&self, https_port: u16, ingress_port: u16) -> Result<(), String> {
        let target = format!("http://127.0.0.1:{ingress_port}");
        let https = format!("--https={https_port}");
        let out = self.run(&["serve", "--bg", &https, &target]).await?;
        if out.status.success() {
            Ok(())
        } else {
            let stderr = crate::process::decode_output(&out.stderr).trim().to_string();
            Err(if stderr.is_empty() { "tailscale serve 失败".into() } else { stderr })
        }
    }

    pub async fn serve_off(&self, https_port: u16) -> Result<(), String> {
        let https = format!("--https={https_port}");
        let out = self.run(&["serve", &https, "off"]).await?;
        if out.status.success() {
            Ok(())
        } else {
            let stderr = crate::process::decode_output(&out.stderr).trim().to_string();
            Err(if stderr.is_empty() { "tailscale serve off 失败".into() } else { stderr })
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn fake_bin(name: &str, body: &str) -> String {
        let dir = std::env::temp_dir().join("finestar-tests");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("{}-{}.sh", name, std::process::id()));
        std::fs::write(&path, format!("#!/bin/sh\n{}\n", body)).unwrap();
        let mut perms = std::fs::metadata(&path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&path, perms).unwrap();
        path.to_string_lossy().to_string()
    }

    #[tokio::test]
    async fn parses_running_status() {
        let bin = fake_bin("ts-ok", r#"cat <<'EOF'
{"BackendState":"Running","Version":"1.104.4-t938213198-gd38c96d6a","Self":{"DNSName":"studio-mac.otter-mesh.ts.net.","TailscaleIPs":["100.101.102.103","fd7a::1"]}}
EOF"#);
        let status = TailscaleProvider::new(bin).status().await;
        assert!(status.installed && status.running && status.logged_in);
        assert_eq!(status.dns_name.as_deref(), Some("studio-mac.otter-mesh.ts.net"));
        assert_eq!(status.ipv4.as_deref(), Some("100.101.102.103"));
        assert_eq!(status.version.as_deref(), Some("1.104.4"));
    }

    #[tokio::test]
    async fn reports_stopped_backend() {
        let bin = fake_bin("ts-off", r#"echo '{"BackendState":"Stopped"}'; exit 0"#);
        let status = TailscaleProvider::new(bin).status().await;
        assert!(status.installed);
        assert!(!status.running);
        assert!(!status.ready());
        assert!(status.detail.is_some());
    }

    #[tokio::test]
    async fn reports_missing_binary() {
        let status = TailscaleProvider::new("/definitely/not/tailscale").status().await;
        assert!(!status.installed);
        assert!(status.detail.is_some());
    }

    #[tokio::test]
    async fn serve_on_and_off_propagate_errors() {
        let ok = fake_bin("ts-serve-ok", "exit 0");
        let p = TailscaleProvider::new(ok);
        assert!(p.serve_on(8443, 18401).await.is_ok());
        assert!(p.serve_off(8443).await.is_ok());

        let bad = fake_bin("ts-serve-bad", "echo 'no funnel permission' >&2; exit 1");
        let p = TailscaleProvider::new(bad);
        let err = p.serve_on(8443, 18401).await.unwrap_err();
        assert!(err.contains("no funnel permission"));
    }
}
