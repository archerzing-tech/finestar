use crate::config::AppConfig;
use crate::models::{self, LocalModel};
use crate::providers::strata::{self, StrataProvider};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Child;

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EngineKind {
    Strata,
    LlamaCpp,
    Maya,
}

impl EngineKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            EngineKind::Strata => "strata",
            EngineKind::LlamaCpp => "llama.cpp",
            EngineKind::Maya => "maya",
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            EngineKind::Strata => "Strata",
            EngineKind::LlamaCpp => "llama.cpp",
            EngineKind::Maya => "Project Maya",
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct EngineProbe {
    pub engine: String,
    pub label: String,
    pub available: bool,
    pub version: Option<String>,
    pub detail: Option<String>,
    pub bin: String,
}

pub fn resolve_engine(model: &LocalModel, cfg: &AppConfig) -> Result<EngineKind, String> {
    let preferred = cfg.engine.trim().to_ascii_lowercase();
    let kind = match preferred.as_str() {
        "strata" => EngineKind::Strata,
        "llama.cpp" | "llamacpp" => EngineKind::LlamaCpp,
        "maya" => EngineKind::Maya,
        _ => match model.format.as_str() {
            "strata" => EngineKind::Strata,
            "maya" => EngineKind::Maya,
            _ if model.profile.is_some() => EngineKind::Strata,
            _ => EngineKind::LlamaCpp,
        },
    };
    match (kind, model.format.as_str()) {
        (EngineKind::Strata, "strata") | (EngineKind::Strata, "gguf") => Ok(kind),
        (EngineKind::LlamaCpp, "gguf") => Ok(kind),
        (EngineKind::Maya, "maya") | (EngineKind::Maya, "gguf") => Ok(kind),
        _ => Err(format!(
            "模型 {} 的格式（{}）不能由引擎 {} 运行",
            model.name,
            model.format,
            kind.label()
        )),
    }
}

fn candidate_dirs(data_dir: Option<&Path>, relative: &[&str]) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(dir) = data_dir {
        let mut p = dir.to_path_buf();
        for part in relative {
            p.push(part);
        }
        out.push(p);
    }
    if let Ok(home) = std::env::var("HOME") {
        let mut p = PathBuf::from(&home).join(".local/share/finestar");
        for part in relative {
            p.push(part);
        }
        out.push(p);
        out.push(PathBuf::from(&home).join(".local/bin").join(relative.last().copied().unwrap_or("")));
    }
    out
}

/// llama-server binaries installed by LocModel (`<LocModel data>/engines`).
fn locmodel_llama_bins(names: &[String]) -> Vec<PathBuf> {
    let Some(root) = models::locmodel_data_dir() else {
        return Vec::new();
    };
    let engines = root.join("engines");
    let mut out: Vec<PathBuf> = Vec::new();
    if let Some(server) = std::fs::read_to_string(engines.join("engine.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|v| v.get("server_path").and_then(|s| s.as_str()).map(str::to_string))
    {
        let p = PathBuf::from(server.trim());
        if p.is_file() {
            out.push(p);
        }
    }
    if let Ok(rd) = std::fs::read_dir(&engines) {
        let mut dirs: Vec<(u64, PathBuf)> = rd
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| {
                let modified = e
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);
                (modified, e.path())
            })
            .collect();
        dirs.sort_by(|a, b| b.0.cmp(&a.0));
        for (_, dir) in dirs {
            for name in names {
                let p = dir.join(name);
                if p.is_file() {
                    out.push(p);
                }
            }
        }
    }
    out
}

pub fn resolve_llama_bin(bin: &str, data_dir: Option<&Path>, engines_dir: Option<&Path>) -> String {
    let bin = bin.trim();
    if !bin.is_empty() && (bin.contains('/') || bin.contains('\\')) {
        return bin.to_string();
    }
    let names: Vec<String> = if cfg!(windows) && !bin.to_ascii_lowercase().ends_with(".exe") {
        vec![format!("{bin}.exe"), bin.to_string()]
    } else {
        vec![bin.to_string()]
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    for name in &names {
        if let Ok(explicit) = std::env::var("LLAMA_SERVER_BIN") {
            if !explicit.trim().is_empty() {
                let p = PathBuf::from(explicit.trim());
                if p.is_file() {
                    return p.to_string_lossy().into_owned();
                }
            }
        }
        if let Some(root) = engines_dir {
            candidates.push(root.join("llama").join(name));
        }
        for dir in candidate_dirs(data_dir, &["engines", "llama", name]) {
            candidates.push(dir);
        }
        if let Ok(home) = std::env::var("HOME") {
            candidates.push(PathBuf::from(&home).join(".local/bin").join(name));
        }
    }
    candidates.extend(locmodel_llama_bins(&names));
    for name in &names {
        candidates.push(PathBuf::from("/opt/homebrew/bin").join(name));
        candidates.push(PathBuf::from("/usr/local/bin").join(name));
        candidates.push(PathBuf::from("/usr/bin").join(name));
    }
    for path in candidates {
        if path.is_file() {
            return path.to_string_lossy().into_owned();
        }
    }
    bin.to_string()
}

pub fn resolve_maya_bin(cfg: &AppConfig) -> Option<String> {
    let configured = cfg.maya_bin.trim();
    if !configured.is_empty() {
        let p = PathBuf::from(configured);
        if p.is_dir() {
            for name in ["maya.py", "maya.sh", "START-MAYA.bat"] {
                let candidate = p.join(name);
                if candidate.is_file() {
                    return Some(candidate.to_string_lossy().into_owned());
                }
            }
        }
        return Some(configured.to_string());
    }
    let root = models::maya_root()?;
    for name in ["maya.py", "maya.sh", "START-MAYA.bat"] {
        let candidate = root.join(name);
        if candidate.is_file() {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    None
}

fn python_command() -> String {
    if cfg!(windows) { "python".into() } else { "python3".into() }
}

pub struct EngineProvider {
    pub kind: EngineKind,
    pub bin: String,
    pub args: Vec<String>,
    pub cwd: Option<PathBuf>,
}

impl EngineProvider {
    pub fn new(kind: EngineKind, cfg: &AppConfig, data_dir: Option<&Path>) -> Self {
        match kind {
            EngineKind::Strata => Self {
                kind,
                bin: crate::providers::strata::resolve_bin_in(&cfg.strata_bin, cfg.engines_root().as_deref()),
                args: cfg.strata_args.clone(),
                cwd: None,
            },
            EngineKind::LlamaCpp => Self {
                kind,
                bin: resolve_llama_bin(&cfg.llama_bin, data_dir, cfg.engines_root().as_deref()),
                args: cfg.llama_args.clone(),
                cwd: None,
            },
            EngineKind::Maya => {
                let bin = resolve_maya_bin(cfg).unwrap_or_default();
                let cwd = Path::new(&bin).parent().map(Path::to_path_buf);
                Self {
                    kind,
                    bin,
                    args: cfg.maya_args.clone(),
                    cwd,
                }
            }
        }
    }

    pub fn expanded_args(&self, model_path: &str, model_profile: &str, upstream_port: &str, model_name: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut skip_next = false;
        for arg in &self.args {
            if skip_next {
                skip_next = false;
                continue;
            }
            if self.kind == EngineKind::Maya && model_profile.is_empty() && arg == "--config" {
                skip_next = true;
                continue;
            }
            out.push(
                arg.replace("{port}", upstream_port)
                    .replace("{model}", model_path)
                    .replace("{profile}", model_profile)
                    .replace("{name}", model_name),
            );
        }
        out
    }

    fn program_and_args(&self, args: &[String]) -> (String, Vec<String>) {
        if self.bin.is_empty() {
            return (String::new(), args.to_vec());
        }
        let lower = self.bin.to_ascii_lowercase();
        if lower.ends_with(".py") {
            let mut out = vec![self.bin.clone()];
            out.extend(args.iter().cloned());
            return (python_command(), out);
        }
        if lower.ends_with(".sh") {
            let mut out = vec![self.bin.clone()];
            out.extend(args.iter().cloned());
            return ("sh".into(), out);
        }
        (self.bin.clone(), args.to_vec())
    }

    pub async fn probe(&self) -> EngineProbe {
        let label = self.kind.label().to_string();
        let engine = self.kind.as_str().to_string();
        match self.kind {
            EngineKind::Strata => {
                let p = StrataProvider::new(self.bin.clone(), self.args.clone()).probe().await;
                EngineProbe {
                    engine,
                    label,
                    available: p.available,
                    version: p.version,
                    detail: p.detail,
                    bin: self.bin.clone(),
                }
            }
            EngineKind::LlamaCpp => {
                if self.bin.is_empty() {
                    return EngineProbe {
                        engine,
                        label,
                        available: false,
                        version: None,
                        detail: Some("未找到 llama-server，请先安装 llama.cpp 或配置路径".into()),
                        bin: self.bin.clone(),
                    };
                }
                let (program, _) = self.program_and_args(&[]);
                let mut cmd = strata::tokio_command(&program);
                cmd.arg("--version").kill_on_drop(true);
                crate::process::tokio_no_window(&mut cmd);
                match tokio::time::timeout(Duration::from_secs(5), cmd.output()).await {
                    Ok(Ok(out)) if out.status.success() => {
                        let text = format!(
                            "{} {}",
                            crate::process::decode_output(&out.stdout),
                            crate::process::decode_output(&out.stderr)
                        );
                        let version = crate::install::extract_version(&text);
                        EngineProbe {
                            engine,
                            label,
                            available: true,
                            version,
                            detail: None,
                            bin: self.bin.clone(),
                        }
                    }
                    Ok(Ok(out)) => EngineProbe {
                        engine,
                        label,
                        available: false,
                        version: None,
                        detail: Some(format!(
                            "{} 无法执行：{}",
                            self.bin,
                            crate::process::decode_output(&out.stderr).trim()
                        )),
                        bin: self.bin.clone(),
                    },
                    Ok(Err(e)) => EngineProbe {
                        engine,
                        label,
                        available: false,
                        version: None,
                        detail: Some(format!("无法执行 {}：{e}", self.bin)),
                        bin: self.bin.clone(),
                    },
                    Err(_) => EngineProbe {
                        engine,
                        label,
                        available: false,
                        version: None,
                        detail: Some("llama-server --version 超时".into()),
                        bin: self.bin.clone(),
                    },
                }
            }
            EngineKind::Maya => {
                if self.bin.is_empty() {
                    return EngineProbe {
                        engine,
                        label,
                        available: false,
                        version: None,
                        detail: Some("未找到 Project Maya（maya.py / maya.sh），请先按 Maya 文档安装".into()),
                        bin: String::new(),
                    };
                }
                let exists = Path::new(&self.bin).is_file() || which_exists(&self.bin);
                if !exists {
                    return EngineProbe {
                        engine,
                        label,
                        available: false,
                        version: None,
                        detail: Some(format!("找不到 Maya 启动文件：{}", self.bin)),
                        bin: self.bin.clone(),
                    };
                }
                let version = read_maya_version(Path::new(&self.bin).parent());
                EngineProbe {
                    engine,
                    label,
                    available: true,
                    version,
                    detail: None,
                    bin: self.bin.clone(),
                }
            }
        }
    }

    pub fn spawn(
        &self,
        args: &[String],
        log_path: &Path,
        internal_key: Option<&str>,
        hf_endpoint: Option<&str>,
    ) -> Result<Child, String> {
        if self.bin.is_empty() {
            return Err(format!("未找到 {} 可执行文件", self.kind.label()));
        }
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let out = std::fs::File::create(log_path).map_err(|e| format!("无法创建 {} 日志：{e}", self.kind.label()))?;
        let err = out.try_clone().map_err(|e| format!("无法创建 {} 日志：{e}", self.kind.label()))?;
        let (program, full_args) = self.program_and_args(args);
        let mut cmd = strata::tokio_command(&program);
        cmd.args(&full_args)
            .stdin(Stdio::null())
            .stdout(Stdio::from(out))
            .stderr(Stdio::from(err))
            .kill_on_drop(true);
        if let Some(cwd) = &self.cwd {
            cmd.current_dir(cwd);
        }
        if self.kind == EngineKind::Strata {
            if let Some(key) = internal_key {
                cmd.env("FINESTAR_STRATA_KEY", key);
            }
        }
        if let Some(endpoint) = hf_endpoint.and_then(crate::accel::effective_hf_endpoint) {
            cmd.env("HF_ENDPOINT", endpoint);
        }
        if self.kind != EngineKind::LlamaCpp {
            cmd.env("PYTHONUTF8", "1").env("PYTHONIOENCODING", "utf-8");
        }
        crate::process::tokio_no_window(&mut cmd);
        cmd.spawn().map_err(|e| format!("无法启动 {}：{e}", self.kind.label()))
    }
}

fn which_exists(name: &str) -> bool {
    if !name.contains('/') && !name.contains('\\') {
        return false;
    }
    Path::new(name).exists()
}

fn read_maya_version(root: Option<&Path>) -> Option<String> {
    let root = root?;
    for name in ["VERSION", "version.txt", "CHANGELOG.md"] {
        let path = root.join(name);
        if let Ok(text) = std::fs::read_to_string(path) {
            if let Some(v) = crate::install::extract_version(&text) {
                return Some(v);
            }
        }
    }
    None
}

pub fn log_path(logs_dir: &Path, kind: EngineKind, run_id: &str) -> PathBuf {
    let name = match kind {
        EngineKind::Strata => "strata",
        EngineKind::LlamaCpp => "llama",
        EngineKind::Maya => "maya",
    };
    logs_dir.join(format!("{name}-{run_id}.log"))
}

pub async fn upstream_ok(client: &reqwest::Client, base: &str) -> Option<f64> {
    strata::upstream_ok(client, base).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_engine_by_model_format() {
        let cfg = AppConfig::default();
        let mut model = LocalModel {
            id: "gguf:a.gguf".into(),
            name: "a".into(),
            format: "gguf".into(),
            quant: None,
            size_bytes: 1,
            path: "/tmp/a.gguf".into(),
            profile: None,
            source: "custom".into(),
            engine: "llama.cpp".into(),
            ready: true,
            launchable: true,
            modified_at: None,
        };
        assert_eq!(resolve_engine(&model, &cfg).unwrap(), EngineKind::LlamaCpp);
        model.format = "strata".into();
        model.engine = "strata".into();
        assert_eq!(resolve_engine(&model, &cfg).unwrap(), EngineKind::Strata);
        model.format = "maya".into();
        model.engine = "maya".into();
        assert_eq!(resolve_engine(&model, &cfg).unwrap(), EngineKind::Maya);
    }

    #[test]
    fn expands_llama_args() {
        let cfg = AppConfig::default();
        let p = EngineProvider::new(EngineKind::LlamaCpp, &cfg, None);
        let args = p.expanded_args("/m/a.gguf", "", "8080", "a");
        assert!(args.contains(&"/m/a.gguf".to_string()));
        assert!(args.contains(&"8080".to_string()));
        assert!(args.contains(&"a".to_string()));
        assert!(!args.iter().any(|a| a.contains('{')));
    }
}
