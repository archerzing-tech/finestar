use serde::Serialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};
use tokio::process::{Child, Command};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct StrataProbe {
    pub available: bool,
    pub version: Option<String>,
    pub detail: Option<String>,
}

pub struct StrataProvider {
    pub bin: String,
    pub args: Vec<String>,
}

pub fn resolve_bin(bin: &str) -> String {
    resolve_bin_in(bin, None)
}

/// Like `resolve_bin`, but also checks `engines_dir/strata` when the user
/// chose a custom folder for downloaded engines.
pub fn resolve_bin_in(bin: &str, engines_dir: Option<&Path>) -> String {
    let bin = bin.trim();
    if bin.contains('/') || bin.contains('\\') {
        return bin.to_string();
    }
    let mut names = vec![bin.to_string()];
    if cfg!(target_os = "windows") && !bin.to_ascii_lowercase().ends_with(".exe") && !bin.to_ascii_lowercase().ends_with(".cmd") {
        names.push(format!("{bin}.cmd"));
        names.push(format!("{bin}.exe"));
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(root) = engines_dir {
        let base = root.join("strata");
        for name in &names {
            candidates.push(base.join("terminal").join("current").join("bin").join(name));
            candidates.push(base.join("terminal").join("bin").join(name));
            candidates.push(base.join("bin").join(name));
            candidates.push(base.join(name));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        candidates.push(PathBuf::from(&home).join(".local/bin").join(bin));
        if cfg!(target_os = "macos") || cfg!(target_os = "linux") {
            candidates.push(
                PathBuf::from(&home)
                    .join(".local/share/strata/terminal/current/bin")
                    .join(bin),
            );
            candidates.push(PathBuf::from(&home).join("Strata/bin").join(bin));
        }
    }
    if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from("/usr/local/bin").join(bin));
        candidates.push(PathBuf::from("/opt/homebrew/bin").join(bin));
    }
    if cfg!(target_os = "linux") {
        candidates.push(PathBuf::from("/usr/local/bin").join(bin));
        candidates.push(PathBuf::from("/usr/bin").join(bin));
    }
    if cfg!(target_os = "windows") {
        for name in &names {
            for base in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
                if let Ok(dir) = std::env::var(base) {
                    candidates.push(PathBuf::from(&dir).join("Strata").join("bin").join(name));
                    candidates.push(
                        PathBuf::from(&dir)
                            .join("Strata")
                            .join("terminal")
                            .join("current")
                            .join("bin")
                            .join(name),
                    );
                    candidates.push(PathBuf::from(&dir).join("Strata").join("terminal").join("bin").join(name));
                    candidates.push(PathBuf::from(&dir).join("Strata").join(name));
                }
            }
            if let Ok(home) = std::env::var("HOME") {
                candidates.push(PathBuf::from(&home).join(".local/bin").join(name));
                candidates.push(PathBuf::from(&home).join("Strata/terminal/current/bin").join(name));
            }
        }
    }
    candidates
        .into_iter()
        .find(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| bin.to_string())
}

/// Build a command for a binary or script, using `cmd.exe /C` for `.cmd`/`.bat` on Windows.
/// Console children (tela, Strata, engine probes, …) must not flash a console window.
pub fn tokio_command(program: &str) -> Command {
    let mut cmd = if cfg!(windows) {
        let lower = program.to_ascii_lowercase();
        if lower.ends_with(".cmd") || lower.ends_with(".bat") {
            let mut c = Command::new("cmd.exe");
            c.arg("/C").arg(program);
            c
        } else {
            Command::new(program)
        }
    } else {
        Command::new(program)
    };
    crate::process::tokio_no_window(&mut cmd);
    cmd
}

pub fn std_command(program: &str) -> std::process::Command {
    let mut cmd = if cfg!(windows) {
        let lower = program.to_ascii_lowercase();
        if lower.ends_with(".cmd") || lower.ends_with(".bat") {
            let mut c = std::process::Command::new("cmd.exe");
            c.arg("/C").arg(program);
            c
        } else {
            std::process::Command::new(program)
        }
    } else {
        std::process::Command::new(program)
    };
    crate::process::std_no_window(&mut cmd);
    cmd
}

impl StrataProvider {
    pub fn new(bin: impl Into<String>, args: Vec<String>) -> Self {
        Self { bin: bin.into(), args }
    }

    pub async fn probe(&self) -> StrataProbe {
        let bin = resolve_bin(&self.bin);
        let mut version_cmd = tokio_command(&bin);
        version_cmd.arg("--version").kill_on_drop(true);
        crate::process::tokio_no_window(&mut version_cmd);
        let output = tokio::time::timeout(Duration::from_secs(3), version_cmd.output()).await;
        match output {
            Ok(Ok(out)) if out.status.success() => {
                let version = crate::process::decode_output(&out.stdout).trim().to_string();
                StrataProbe {
                    available: true,
                    version: if version.is_empty() { None } else { Some(version) },
                    detail: None,
                }
            }
            Ok(Ok(out)) => StrataProbe {
                available: false,
                version: None,
                detail: Some(crate::process::decode_output(&out.stderr).trim().to_string()),
            },
            Ok(Err(e)) => StrataProbe {
                available: false,
                version: None,
                detail: Some(format!("无法执行 {}：{e}", self.bin)),
            },
            Err(_) => StrataProbe {
                available: false,
                version: None,
                detail: Some("strata --version 超时".into()),
            },
        }
    }

    pub fn expanded_args(&self, model_path: &str, model_profile: &str, upstream_port: &str) -> Vec<String> {
        self.args
            .iter()
            .map(|a| {
                a.replace("{port}", upstream_port)
                    .replace("{model}", model_path)
                    .replace("{profile}", model_profile)
            })
            .collect()
    }

    pub fn spawn(
        &self,
        args: &[String],
        log_path: &Path,
        internal_key: Option<&str>,
        hf_endpoint: Option<&str>,
    ) -> Result<Child, String> {
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let out = std::fs::File::create(log_path).map_err(|e| format!("无法创建 Strata 日志：{e}"))?;
        let err = out.try_clone().map_err(|e| format!("无法创建 Strata 日志：{e}"))?;
        let mut cmd = tokio_command(&resolve_bin(&self.bin));
        cmd.args(args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .kill_on_drop(true);
        if let Some(key) = internal_key {
            cmd.env("FINESTAR_STRATA_KEY", key);
        }
        if let Some(endpoint) = hf_endpoint.and_then(crate::accel::effective_hf_endpoint) {
            cmd.env("HF_ENDPOINT", endpoint);
        }
        // Strata may check its update feed / download engines from the runtime
        // process; pass the configured download proxy so it can reach GitHub.
        crate::downloads::apply_proxy_env(&mut cmd);
        // Keep Strata (a Python app) output UTF-8 so logs stay readable on Windows.
        cmd.env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8");
        crate::process::tokio_no_window(&mut cmd);
        cmd.spawn().map_err(|e| format!("无法启动 {}：{e}", self.bin))
    }
}

pub fn upstream_port(upstream_url: &str) -> String {
    upstream_url
        .split("://")
        .nth(1)
        .and_then(|rest| rest.split('/').next())
        .and_then(|host| host.rsplit(':').next())
        .filter(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        .unwrap_or("8080")
        .to_string()
}

pub async fn upstream_ok(client: &reqwest::Client, base: &str) -> Option<f64> {
    let base = base.trim_end_matches('/');
    let started = Instant::now();
    for path in ["/health", "/v1/models"] {
        let attempt = client.get(format!("{base}{path}")).timeout(Duration::from_secs(2)).send().await;
        if let Ok(resp) = attempt {
            if path == "/health" {
                if resp.status().is_success() {
                    return Some(started.elapsed().as_secs_f64() * 1000.0);
                }
            } else {
                return Some(started.elapsed().as_secs_f64() * 1000.0);
            }
        }
    }
    None
}

/// Parse the OpenAI/llama.cpp-compatible `/slots` payload into
/// `(used, max)` where `used` counts slots currently processing a request.
pub fn parse_slots(value: &Value) -> Option<(u32, u32)> {
    let items: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![value],
        _ => return None,
    };
    let mut used = 0u32;
    let mut max = 0u32;
    for item in items {
        if !item.is_object() {
            continue;
        }
        max += 1;
        let processing = item
            .get("is_processing")
            .and_then(Value::as_bool)
            .or_else(|| item.get("processing").and_then(Value::as_bool))
            .unwrap_or(false);
        if processing {
            used += 1;
        }
    }
    if max == 0 {
        None
    } else {
        Some((used, max))
    }
}

/// Read `/slots` from the upstream engine to report live concurrency.
pub async fn fetch_slots(
    client: &reqwest::Client,
    base: &str,
    internal_key: Option<&str>,
) -> Option<(u32, u32)> {
    let base = base.trim_end_matches('/');
    let mut req = client
        .get(format!("{base}/slots"))
        .timeout(Duration::from_secs(2));
    if let Some(key) = internal_key.filter(|k| !k.trim().is_empty()) {
        req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {}", key.trim()));
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.bytes().await.ok()?;
    let value: Value = serde_json::from_slice(&body).ok()?;
    parse_slots(&value)
}

pub fn strata_log_path(logs_dir: &Path, run_id: &str) -> PathBuf {
    logs_dir.join(format!("strata-{run_id}.log"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_port_from_upstream_url() {
        assert_eq!(upstream_port("http://127.0.0.1:8080"), "8080");
        assert_eq!(upstream_port("http://127.0.0.1:9123/"), "9123");
        assert_eq!(upstream_port("http://localhost"), "8080");
    }

    #[test]
    fn expands_args() {
        let p = StrataProvider::new(
            "strata",
            vec![
                "serve".into(),
                "--profile".into(),
                "{profile}".into(),
                "--port".into(),
                "{port}".into(),
                "--model".into(),
                "{model}".into(),
            ],
        );
        let args = p.expanded_args("/m/qwen.gguf", "/profiles/qwen.json", "8080");
        assert_eq!(
            args,
            vec!["serve", "--profile", "/profiles/qwen.json", "--port", "8080", "--model", "/m/qwen.gguf"]
        );
    }

    #[test]
    fn parses_slots_payload() {
        let single = serde_json::json!([{ "id": 0, "is_processing": true }]);
        assert_eq!(parse_slots(&single), Some((1, 1)));
        let multi = serde_json::json!([
            { "id": 0, "is_processing": true },
            { "id": 1, "is_processing": false },
            { "id": 2, "is_processing": false },
            { "id": 3, "is_processing": false }
        ]);
        assert_eq!(parse_slots(&multi), Some((1, 4)));
        let object = serde_json::json!({ "id": 0, "is_processing": false });
        assert_eq!(parse_slots(&object), Some((0, 1)));
        assert_eq!(parse_slots(&serde_json::json!([])), None);
        assert_eq!(parse_slots(&serde_json::json!("nope")), None);
    }

    #[tokio::test]
    async fn probe_reports_missing_binary() {
        let p = StrataProvider::new("/definitely/not/strata", vec![]);
        let probe = p.probe().await;
        assert!(!probe.available);
        assert!(probe.detail.is_some());
    }
}
