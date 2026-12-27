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
    /// Login URL when the client is installed and running but not signed in.
    #[serde(default)]
    pub auth_url: Option<String>,
}

impl TailscaleStatus {
    pub fn ready(&self) -> bool {
        self.installed && self.running && self.logged_in && self.dns_name.is_some()
    }
}

pub struct TailscaleProvider {
    pub bin: String,
}

fn spawn_up(bin: &str) -> Result<(), String> {
    let mut cmd = std::process::Command::new(bin);
    cmd.arg("up")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    crate::process::std_no_window(&mut cmd);
    cmd.spawn()
        .map(|_| ())
        .map_err(|e| format!("无法执行 {bin} up：{e}"))
}

/// Open a URL in the user's default browser. Best effort; errors are ignored.
fn open_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        let mut cmd = std::process::Command::new("rundll32");
        cmd.args(["url.dll,FileProtocolHandler", url])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        crate::process::std_no_window(&mut cmd);
        let _ = cmd.spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = url;
    }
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
        // Prefer the installed CLI version on disk over the running daemon's
        // reported version: after an update the service may still report the
        // previous version until it restarts, which looked like "still needs
        // update" in the UI.
        let version = match self.cli_version().await {
            Some(v) => Some(v),
            None => parsed
                .get("Version")
                .and_then(Value::as_str)
                .and_then(crate::install::extract_version),
        };
        let auth_url = parsed
            .get("AuthURL")
            .and_then(Value::as_str)
            .map(|u| u.trim().to_string())
            .filter(|u| !u.is_empty());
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
            auth_url,
        }
    }

    /// Open the current login URL in the default browser when one exists.
    pub async fn open_login(&self) -> bool {
        let status = self.status().await;
        if let Some(url) = status.auth_url.as_deref() {
            open_browser(url);
            true
        } else {
            false
        }
    }

    /// Start Tailscale on the host and trigger login if needed.
    pub async fn start(&self) -> Result<TailscaleStatus, String> {
        let native_ui = self.start_host().await?;
        let mut last = self.status().await;
        for _ in 0..12 {
            if last.ready() || last.running || last.auth_url.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
            last = self.status().await;
        }
        // Not signed in yet: open the login page in the browser, unless the
        // native Tailscale app (Windows tray / macOS menu) already shows it.
        if !last.ready() && !native_ui {
            if let Some(url) = last.auth_url.as_deref() {
                open_browser(url);
            }
        }
        Ok(last)
    }

    /// Returns true when the native Tailscale app was started and shows the login UI itself.
    async fn start_host(&self) -> Result<bool, String> {
        #[cfg(windows)]
        {
            let bin = resolve_bin(&self.bin);
            let query = Command::new("sc").args(["query", "Tailscale"]).output().await;
            let service_running = query
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).to_ascii_uppercase().contains("RUNNING"))
                .unwrap_or(false);
            if !service_running {
                let ps = "$p = Start-Process -FilePath powershell.exe -ArgumentList '-NoProfile','-WindowStyle','Hidden','-Command','Start-Service -Name Tailscale -ErrorAction Stop' -Verb RunAs -Wait -PassThru; exit $p.ExitCode";
                let out = self
                    .run_program("powershell", &["-NoProfile", "-WindowStyle", "Hidden", "-Command", ps], 120)
                    .await?;
                if !out.status.success() {
                    return Err("启动 Tailscale 服务失败（可能需要管理员授权）".into());
                }
            }
            // The tray app (IPN) brings the Windows backend up and shows the login UI.
            let ipn = std::path::Path::new(&bin).with_file_name("tailscale-ipn.exe");
            let ipn = if ipn.exists() {
                ipn
            } else {
                std::path::PathBuf::from(r"C:\Program Files\Tailscale\tailscale-ipn.exe")
            };
            let mut tray = false;
            if ipn.exists() {
                let mut cmd = std::process::Command::new(&ipn);
                cmd.stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
                cmd.spawn()
                    .map_err(|e| format!("无法启动 Tailscale 托盘程序：{e}"))?;
                tray = true;
            }
            let _ = spawn_up(&bin);
            Ok(tray)
        }
        #[cfg(target_os = "macos")]
        {
            let out = self.run_program("open", &["-a", "Tailscale"], 15).await;
            if out.map(|o| o.status.success()).unwrap_or(false) {
                return Ok(true);
            }
            let _ = spawn_up(&resolve_bin(&self.bin));
            Ok(false)
        }
        #[cfg(target_os = "linux")]
        {
            let _ = self.run_program("pkexec", &["systemctl", "start", "tailscaled"], 60).await;
            let _ = spawn_up(&resolve_bin(&self.bin));
            Ok(false)
        }
        #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
        {
            Err("当前系统不支持自动启动 Tailscale".into())
        }
    }

    async fn run_program(
        &self,
        program: &str,
        args: &[&str],
        timeout_secs: u64,
    ) -> Result<std::process::Output, String> {
        let mut cmd = Command::new(program);
        cmd.args(args).kill_on_drop(true);
        crate::process::tokio_no_window(&mut cmd);
        tokio::time::timeout(Duration::from_secs(timeout_secs), cmd.output())
            .await
            .map_err(|_| format!("{program} 超时"))?
            .map_err(|e| format!("无法执行 {program}：{e}"))
    }

    pub async fn serve_on(&self, https_port: u16, ingress_port: u16) -> Result<(), String> {
        use tokio::io::{AsyncBufReadExt, BufReader};

        let target = format!("http://127.0.0.1:{ingress_port}");
        let https = format!("--https={https_port}");
        let mut cmd = Command::new(resolve_bin(&self.bin));
        cmd.args(["serve", "--bg", &https, &target])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        crate::process::tokio_no_window(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| format!("无法执行 {}：{e}", self.bin))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        if let Some(out) = stdout {
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = stderr {
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let mut collected: Vec<String> = Vec::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(deadline) => {
                    let _ = child.kill().await;
                    let detail = collected.join(" ").trim().to_string();
                    return Err(if detail.is_empty() {
                        "tailscale serve 超时".into()
                    } else {
                        format!("tailscale serve 超时：{detail}")
                    });
                }
                line = rx.recv() => {
                    match line {
                        Some(l) => {
                            let l = l.trim().to_string();
                            if l.is_empty() {
                                continue;
                            }
                            if let Some(url) = l.split_whitespace().find(|w| {
                                w.starts_with("https://login.tailscale.com/")
                                    || w.starts_with("http://login.tailscale.com/")
                            }) {
                                let _ = child.kill().await;
                                let _ = child.wait().await;
                                return Err(format!(
                                    "Tailscale Serve 未启用。请先打开 {url} 启用 Serve，然后再次点击「开启远程访问」。"
                                ));
                            }
                            collected.push(l);
                        }
                        None => break,
                    }
                }
            }
        }
        let status = child.wait().await.map_err(|e| format!("tailscale serve 失败：{e}"))?;
        if status.success() {
            Ok(())
        } else {
            let detail = collected.join(" ").trim().to_string();
            Err(if detail.is_empty() { "tailscale serve 失败".into() } else { detail })
        }
    }

    pub async fn funnel_on(&self, https_port: u16, target_host: &str, ingress_port: u16) -> Result<(), String> {
        use tokio::io::{AsyncBufReadExt, BufReader};

        let target = format!("http://{target_host}:{ingress_port}");
        let https = format!("--https={https_port}");
        let mut cmd = Command::new(resolve_bin(&self.bin));
        cmd.args(["funnel", "--bg", &https, &target])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        crate::process::tokio_no_window(&mut cmd);
        let mut child = cmd.spawn().map_err(|e| format!("无法执行 {}：{e}", self.bin))?;
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        if let Some(out) = stdout {
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(out).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        if let Some(err) = stderr {
            let tx = tx.clone();
            tokio::spawn(async move {
                let mut lines = BufReader::new(err).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    if tx.send(line).is_err() {
                        break;
                    }
                }
            });
        }
        drop(tx);
        let mut collected: Vec<String> = Vec::new();
        // Enabling Funnel for the first time makes the CLI print an admin-console
        // link and wait, so stream the output and catch that link instead of timing out.
        let deadline = tokio::time::Instant::now() + Duration::from_secs(25);
        loop {
            tokio::select! {
                _ = tokio::time::sleep_until(deadline) => {
                    let _ = child.kill().await;
                    let detail = collected.join(" ").trim().to_string();
                    return Err(if detail.is_empty() {
                        "tailscale funnel 超时".into()
                    } else {
                        format!("tailscale funnel 超时：{detail}")
                    });
                }
                line = rx.recv() => {
                    match line {
                        Some(l) => {
                            let l = l.trim().to_string();
                            if l.is_empty() {
                                continue;
                            }
                            if let Some(url) = l.split_whitespace().find(|w| {
                                w.starts_with("https://login.tailscale.com/")
                                    || w.starts_with("http://login.tailscale.com/")
                            }) {
                                let _ = child.kill().await;
                                let _ = child.wait().await;
                                let url = url.trim_end_matches(|c: char| matches!(c, '.' | ',' | ')' | ';')).to_string();
                                if !cfg!(test) {
                                    open_browser(&url);
                                }
                                return Err(format!(
                                    "Tailscale Funnel 未启用。已打开 {url}，请在浏览器中启用 Funnel，然后再次点击「开启公网访问」。"
                                ));
                            }
                            collected.push(l);
                        }
                        None => break,
                    }
                }
            }
        }
        let status = child.wait().await.map_err(|e| format!("tailscale funnel 失败：{e}"))?;
        if status.success() {
            Ok(())
        } else {
            let detail = collected.join(" ").trim().to_string();
            Err(if detail.is_empty() { "tailscale funnel 失败".into() } else { detail })
        }
    }

    pub async fn funnel_off(&self, https_port: u16) -> Result<(), String> {
        let https = format!("--https={https_port}");
        let out = self.run(&["funnel", &https, "off"]).await?;
        if out.status.success() {
            Ok(())
        } else {
            let stderr = crate::process::decode_output(&out.stderr).trim().to_string();
            Err(if stderr.is_empty() { "tailscale funnel off 失败".into() } else { stderr })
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

    #[tokio::test]
    async fn funnel_on_reports_enable_link_instead_of_timeout() {
        let bin = fake_bin(
            "ts-funnel-link",
            "echo 'Funnel is not enabled on your tailnet.'; echo 'https://login.tailscale.com/f/funnel?node=abc'; sleep 10",
        );
        let p = TailscaleProvider::new(bin);
        let err = p.funnel_on(8443, "100.64.0.1", 18401).await.unwrap_err();
        assert!(err.contains("https://login.tailscale.com/f/funnel?node=abc"));
        assert!(err.contains("Funnel 未启用"));
    }
}
