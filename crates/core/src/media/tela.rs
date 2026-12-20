use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Clone, Debug, Serialize, Default)]
pub struct TelaProbe {
    pub available: bool,
    pub path: Option<String>,
    pub version: Option<String>,
    pub detail: Option<String>,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct TelaDoctor {
    pub ok: bool,
    pub raw: Option<serde_json::Value>,
    pub detail: Option<String>,
}

fn exe_name() -> &'static str {
    if cfg!(windows) {
        "tela.exe"
    } else {
        "tela"
    }
}

fn is_executable(p: &Path) -> bool {
    p.is_file()
}

fn path_lookup(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join(name);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

pub fn resolve_bin(configured: &str) -> Option<PathBuf> {
    let configured = configured.trim();
    if !configured.is_empty() && configured != "tela" {
        let p = PathBuf::from(configured);
        if is_executable(&p) {
            return Some(p);
        }
        if !configured.contains(std::path::MAIN_SEPARATOR) {
            return path_lookup(configured);
        }
        return None;
    }
    if let Ok(root) = std::env::var("TELA_ROOT") {
        let candidate = Path::new(root.trim()).join("bin").join(exe_name());
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        let candidate = PathBuf::from(home).join(".tela").join("bin").join(exe_name());
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    path_lookup(exe_name())
}

pub fn models_dir(configured: &str) -> PathBuf {
    let configured = configured.trim();
    if !configured.is_empty() {
        return PathBuf::from(configured);
    }
    if let Ok(env) = std::env::var("TELA_MODELS") {
        if !env.trim().is_empty() {
            return PathBuf::from(env.trim());
        }
    }
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    home.join(".tela").join("models")
}

pub async fn probe(configured_bin: &str) -> TelaProbe {
    let Some(bin) = resolve_bin(configured_bin) else {
        return TelaProbe {
            available: false,
            path: None,
            version: None,
            detail: Some("未找到 tela 可执行文件".into()),
        };
    };
    let output = crate::providers::strata::tokio_command(&bin.to_string_lossy())
        .arg("--version")
        .output()
        .await;
    match output {
        Ok(out) => {
            let text = String::from_utf8_lossy(&out.stdout);
            let err = String::from_utf8_lossy(&out.stderr);
            let first = text
                .lines()
                .chain(err.lines())
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or("")
                .to_string();
            let version = extract_version(&first);
            TelaProbe {
                available: out.status.success() || version.is_some(),
                path: Some(bin.to_string_lossy().into_owned()),
                version,
                detail: if out.status.success() {
                    None
                } else {
                    Some(format!("tela --version 失败：{first}"))
                },
            }
        }
        Err(e) => TelaProbe {
            available: false,
            path: Some(bin.to_string_lossy().into_owned()),
            version: None,
            detail: Some(format!("无法执行 tela：{e}")),
        },
    }
}

fn extract_version(line: &str) -> Option<String> {
    line.split(|c: char| c.is_whitespace() || c == 'v' || c == 'V')
        .find(|tok| {
            let t = tok.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.');
            t.chars().next().map(|c| c.is_ascii_digit()).unwrap_or(false) && t.contains('.')
        })
        .map(|s| s.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '.').to_string())
}

pub async fn doctor(configured_bin: &str, models_dir: &Path, ffmpeg_dir: &str) -> TelaDoctor {
    let Some(bin) = resolve_bin(configured_bin) else {
        return TelaDoctor {
            ok: false,
            raw: None,
            detail: Some("未找到 tela 可执行文件".into()),
        };
    };
    let mut cmd = crate::providers::strata::tokio_command(&bin.to_string_lossy());
    cmd.args(["doctor", "--json"]);
    cmd.env("TELA_MODELS", models_dir);
    apply_ffmpeg_env(&mut cmd, ffmpeg_dir);
    match cmd.output().await {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            let raw = serde_json::from_str::<serde_json::Value>(stdout.trim()).ok();
            TelaDoctor {
                ok: out.status.success(),
                raw,
                detail: if out.status.success() {
                    None
                } else {
                    let msg = stderr.trim();
                    Some(if msg.is_empty() { "tela doctor 失败".into() } else { msg.chars().take(400).collect() })
                },
            }
        }
        Err(e) => TelaDoctor {
            ok: false,
            raw: None,
            detail: Some(format!("无法执行 tela doctor：{e}")),
        },
    }
}

pub fn apply_ffmpeg_env(cmd: &mut tokio::process::Command, ffmpeg_dir: &str) {
    let dir = ffmpeg_dir.trim();
    if dir.is_empty() {
        return;
    }
    let existing = std::env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![PathBuf::from(dir)];
    paths.extend(std::env::split_paths(&existing));
    if let Ok(joined) = std::env::join_paths(paths) {
        cmd.env("PATH", joined);
    }
}

fn parse_percent(line: &str) -> Option<f64> {
    let idx = line.find('%')?;
    let bytes = line.as_bytes();
    let mut start = idx;
    while start > 0 {
        let c = bytes[start - 1];
        if c.is_ascii_digit() || c == b'.' {
            start -= 1;
        } else {
            break;
        }
    }
    if start == idx {
        return None;
    }
    line[start..idx].parse::<f64>().ok().map(|v| (v / 100.0).clamp(0.0, 1.0))
}

pub struct RenderOutcome {
    pub success: bool,
    pub exit_code: Option<i32>,
    pub canceled: bool,
    pub tail: String,
}

pub struct RenderRequest<'a> {
    pub bin: &'a Path,
    pub argv: &'a [String],
    pub models_dir: &'a Path,
    pub ffmpeg_dir: &'a str,
    pub log_path: &'a Path,
    pub cancel: Arc<AtomicBool>,
}

pub async fn run_render<F>(req: RenderRequest<'_>, mut on_progress: F) -> RenderOutcome
where
    F: FnMut(f64, Option<&str>),
{
    if let Some(parent) = req.log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut cmd = crate::providers::strata::tokio_command(&req.bin.to_string_lossy());
    cmd.args(req.argv);
    cmd.env("TELA_MODELS", req.models_dir);
    apply_ffmpeg_env(&mut cmd, req.ffmpeg_dir);
    cmd.stdin(Stdio::null());
    cmd.stdout(Stdio::piped());
    cmd.stderr(Stdio::piped());
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            return RenderOutcome {
                success: false,
                exit_code: None,
                canceled: false,
                tail: format!("无法启动 tela：{e}"),
            };
        }
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    if let Some(pipe) = stdout {
        let tx = tx.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let mut lines = BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    if let Some(pipe) = stderr {
        let tx = tx.clone();
        tokio::spawn(async move {
            use tokio::io::{AsyncBufReadExt, BufReader};
            let mut lines = BufReader::new(pipe).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    }
    drop(tx);

    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(req.log_path)
        .ok();
    let mut tail_lines: Vec<String> = Vec::new();
    let mut canceled = false;
    let mut ticker = tokio::time::interval(std::time::Duration::from_millis(300));
    let exit_status = loop {
        tokio::select! {
            _ = ticker.tick() => {
                if req.cancel.load(Ordering::Relaxed) && !canceled {
                    canceled = true;
                    crate::process::kill_process_tree(&mut child).await;
                }
            }
            line = rx.recv() => {
                if let Some(line) = line {
                    use std::io::Write;
                    if let Some(f) = log.as_mut() {
                        let _ = writeln!(f, "{line}");
                    }
                    if let Some(p) = parse_percent(&line) {
                        on_progress(p, Some("render"));
                    }
                    tail_lines.push(line);
                    if tail_lines.len() > 40 {
                        tail_lines.remove(0);
                    }
                }
            }
            status = child.wait() => {
                break status.ok();
            }
        }
    };
    // Drain remaining lines briefly.
    let drain_deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(300);
    while tokio::time::Instant::now() < drain_deadline {
        match tokio::time::timeout(std::time::Duration::from_millis(100), rx.recv()).await {
            Ok(Some(line)) => {
                tail_lines.push(line);
                if tail_lines.len() > 40 {
                    tail_lines.remove(0);
                }
            }
            _ => break,
        }
    }
    let exit_code = exit_status.and_then(|s| s.code());
    RenderOutcome {
        success: exit_status.map(|s| s.success()).unwrap_or(false) && !canceled,
        exit_code,
        canceled,
        tail: tail_lines.join("\n"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_versions_and_percent() {
        assert_eq!(extract_version("tela 0.5.25"), Some("0.5.25".into()));
        assert_eq!(extract_version("tela version v1.2.3"), Some("1.2.3".into()));
        assert_eq!(extract_version("no version here"), None);
        let p = parse_percent("frame 10/73 13.7% done").unwrap();
        assert!((p - 0.137).abs() < 1e-6);
        assert_eq!(parse_percent("no progress"), None);
    }

    #[test]
    fn resolves_explicit_bin_path() {
        let dir = std::env::temp_dir().join(format!("finestar-tela-test-{}", rand::random::<u32>()));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join(if cfg!(windows) { "tela.exe" } else { "tela" });
        std::fs::write(&fake, "fake").unwrap();
        assert_eq!(resolve_bin(&fake.to_string_lossy()), Some(fake.clone()));
        let _ = std::fs::remove_dir_all(dir);
    }
}
