//! Local model library.
//!
//! FineStar does not download or copy weights itself in this slice: it discovers
//! what is already installed on this machine, using the same layouts as the
//! tools that put the files there:
//!
//! - Strata model run configs (`<Strata data>/terminal/current/strata-*.json`),
//!   which carry the model name and the `strata serve --profile` path.
//! - LocModel (`<LocModel data>/settings.json` → `models_dir`) for plain GGUF
//!   models stored under the same folder LocModel manages.
//!
//! Discovery is read-only: no file is moved, imported or executed.

use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Directory names that hold non-chat assets (image models, side cars, downloads)
/// and are not offered as selectable inference models.
const SKIP_DIRS: &[&str] = &[
    "strata",
    "image",
    "images",
    "loras",
    "vae",
    "comfyui",
    "engines",
    "downloads",
];
const MAX_SCAN_DEPTH: usize = 4;

/// Quantisation tokens recognised in file names; longest first so that
/// `Q4_K_M` wins over `Q4_K`.
const QUANTS: &[&str] = &[
    "UD-Q4_K_XL",
    "UD-Q4_K_L",
    "UD-Q4_K_M",
    "UD-Q4_K_S",
    "Q4_K_M",
    "Q4_K_S",
    "Q4_K_L",
    "Q5_K_M",
    "Q5_K_S",
    "Q3_K_M",
    "Q3_K_S",
    "Q3_K_L",
    "Q2_K_S",
    "IQ4_XS",
    "IQ4_NL",
    "IQ3_XXS",
    "IQ3_XS",
    "IQ2_XXS",
    "IQ2_XS",
    "IQ2_M",
    "IQ1_S",
    "IQ1_M",
    "MXFP4",
    "Q6_K",
    "Q5_K",
    "Q4_K",
    "Q3_K",
    "Q2_K",
    "Q8_0",
    "Q6_0",
    "Q5_0",
    "Q5_1",
    "Q4_0",
    "Q4_1",
    "Q3_0",
    "Q2_0",
    "BF16",
    "F16",
    "F32",
];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LocalModel {
    /// Stable identifier: `strata:<model_name>`, `gguf:<relative path>` or `manual:<path>`.
    pub id: String,
    pub name: String,
    /// `strata` or `gguf`.
    pub format: String,
    pub quant: Option<String>,
    pub size_bytes: u64,
    /// Main model artifact; for Strata models this is the largest `.strata`
    /// file in the model folder (or the `--native` file when none exists).
    pub path: String,
    /// Strata run config usable with `strata serve --profile <path>`.
    pub profile: Option<String>,
    /// `strata`, `locmodel`, `custom` or `manual`.
    pub source: String,
    /// Engine used to launch this model: `strata`, `llama.cpp` or `maya`.
    #[serde(default)]
    pub engine: String,
    pub ready: bool,
    /// Whether the current launch template can start this model.
    pub launchable: bool,
    pub modified_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ModelScan {
    pub models_dir: Option<String>,
    pub locmodel_dir: Option<String>,
    pub strata_dir: Option<String>,
    pub selected_id: Option<String>,
    pub models: Vec<LocalModel>,
}

pub fn path_display(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn system_time_secs(time: SystemTime) -> Option<i64> {
    time.duration_since(UNIX_EPOCH).ok().map(|d| d.as_secs() as i64)
}

/// LocModel data directory (`settings.json`, `apis.json`, `engines/`).
pub fn locmodel_data_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("LOCMODEL_DATA_DIR") {
        let p = PathBuf::from(dir);
        if !p.as_os_str().is_empty() {
            return Some(p);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "windows") {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(PathBuf::from(&local).join("LocModelData"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if cfg!(target_os = "macos") {
            candidates.push(PathBuf::from(&home).join("Library/Application Support/LocModelData"));
        } else if cfg!(target_os = "linux") {
            candidates.push(PathBuf::from(&home).join(".local/share/LocModelData"));
            candidates.push(PathBuf::from(&home).join(".config/LocModelData"));
        }
    }
    candidates.into_iter().find(|p| p.join("settings.json").is_file())
}

/// Models directory recorded in LocModel's `settings.json`.
pub fn locmodel_models_dir(locmodel_dir: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(locmodel_dir.join("settings.json")).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let dir = value.get("models_dir").and_then(|v| v.as_str())?.trim();
    if dir.is_empty() {
        return None;
    }
    Some(PathBuf::from(dir))
}

/// Strata data directory (`terminal/`, `launch/`, `components/`).
pub fn strata_data_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("STRATA_DATA_DIR") {
        let p = PathBuf::from(dir);
        if !p.as_os_str().is_empty() {
            return Some(p);
        }
    }
    let mut candidates: Vec<PathBuf> = Vec::new();
    if cfg!(target_os = "windows") {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(PathBuf::from(&local).join("Strata"));
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.trim().is_empty() {
            candidates.push(PathBuf::from(&xdg).join("strata"));
            candidates.push(PathBuf::from(&xdg).join("Strata"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if cfg!(target_os = "macos") {
            candidates.push(PathBuf::from(&home).join("Library/Application Support/Strata"));
            candidates.push(PathBuf::from(&home).join(".local/share/strata"));
            candidates.push(PathBuf::from(&home).join(".local/share/Strata"));
        } else if cfg!(target_os = "linux") {
            candidates.push(PathBuf::from(&home).join(".local/share/strata"));
            candidates.push(PathBuf::from(&home).join(".local/share/Strata"));
            candidates.push(PathBuf::from(&home).join(".config/strata"));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.join("terminal").is_dir() || p.join("launch").is_dir())
}

/// Recognise a GGUF quantisation label from a file name or path.
pub fn extract_quant(text: &str) -> Option<String> {
    let upper = text.to_ascii_uppercase();
    QUANTS
        .iter()
        .find(|q| upper.contains(**q))
        .map(|q| (*q).to_string())
}

fn dir_size(dir: &Path) -> u64 {
    let mut total = 0;
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    for entry in entries.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            total += dir_size(&entry.path());
        } else if ft.is_file() {
            total += entry.metadata().map(|m| m.len()).unwrap_or(0);
        }
    }
    total
}

/// The model folder is the `<...>/models/<id>` ancestor when the config points
/// into a Strata models tree, otherwise the parent of the first model file.
fn model_root_from_paths(paths: &[PathBuf]) -> Option<PathBuf> {
    for p in paths {
        let comps: Vec<Component> = p.components().collect();
        for (i, comp) in comps.iter().enumerate() {
            if let Component::Normal(name) = comp {
                if name.to_string_lossy() == "models" && i + 1 < comps.len() {
                    let mut root = PathBuf::new();
                    for part in &comps[..=i + 1] {
                        root.push(part.as_os_str());
                    }
                    if root.is_dir() {
                        return Some(root);
                    }
                }
            }
        }
    }
    paths.first().and_then(|p| p.parent()).map(Path::to_path_buf)
}

fn largest_strata_file(dir: &Path) -> Option<PathBuf> {
    let mut best: Option<(u64, PathBuf)> = None;
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        let is_strata = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case("strata"))
            .unwrap_or(false);
        if !is_strata {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        if best.as_ref().map(|(s, _)| size > *s).unwrap_or(true) {
            best = Some((size, path));
        }
    }
    best.map(|(_, p)| p)
}

fn strata_model_from_config(cfg_path: &Path) -> Option<LocalModel> {
    let text = std::fs::read_to_string(cfg_path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    let name = value
        .get("model_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .or_else(|| {
            cfg_path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(|s| s.trim_start_matches("strata-").to_string())
        })?;

    let args: Vec<String> = value
        .get("args")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();

    let mut model_paths: Vec<PathBuf> = Vec::new();
    let mut native: Option<PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        let flag = &args[i];
        if flag.starts_with("--") {
            if let Some(val) = args.get(i + 1).filter(|v| !v.starts_with("--")) {
                let p = PathBuf::from(val);
                let ext = p
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if matches!(ext.as_str(), "strata" | "gguf" | "bin" | "json") {
                    if flag == "--native" {
                        native = Some(p.clone());
                    }
                    model_paths.push(p);
                }
                i += 2;
                continue;
            }
        }
        i += 1;
    }

    let root = model_root_from_paths(&model_paths);
    let primary = root
        .as_deref()
        .and_then(largest_strata_file)
        .or(native)
        .or_else(|| model_paths.first().cloned())?;

    let core_paths: Vec<&PathBuf> = model_paths
        .iter()
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .map(|e| matches!(e.to_ascii_lowercase().as_str(), "strata" | "gguf"))
                .unwrap_or(false)
        })
        .collect();
    let ready = !core_paths.is_empty() && core_paths.iter().all(|p| p.is_file());

    let quant_haystack = model_paths
        .iter()
        .map(|p| path_display(p))
        .chain(root.iter().map(|p| path_display(p)))
        .collect::<Vec<_>>()
        .join(" ");

    Some(LocalModel {
        id: format!("strata:{name}"),
        name,
        format: "strata".into(),
        quant: extract_quant(&quant_haystack),
        size_bytes: root.as_deref().map(dir_size).unwrap_or(0),
        path: path_display(&primary),
        profile: Some(path_display(cfg_path)),
        source: "strata".into(),
        engine: "strata".into(),
        ready,
        launchable: true,
        modified_at: std::fs::metadata(cfg_path)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(system_time_secs),
    })
}

fn strata_config_dirs(strata_dir: &Path) -> Vec<PathBuf> {
    let base = strata_dir.join("terminal");
    let mut dirs: Vec<PathBuf> = Vec::new();
    let current = base.join("current");
    if current.is_dir() {
        dirs.push(current);
    }
    let mut versions: Vec<(String, PathBuf)> = std::fs::read_dir(&base)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    versions.sort_by(|a, b| b.0.cmp(&a.0));
    dirs.extend(versions.into_iter().map(|(_, p)| p));
    dirs
}

/// Resolve a configured Strata run config path. A Strata update switches
/// `terminal/current` to a new version folder and may leave profiles written
/// by the old version behind, so fall back to the same file in another
/// installed Strata version.
pub fn resolve_strata_profile(profile: &str) -> Option<PathBuf> {
    let trimmed = profile.trim();
    if trimmed.is_empty() {
        return None;
    }
    let path = Path::new(trimmed);
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let file = path.file_name()?;
    let strata = strata_data_dir()?;
    let base = strata.join("terminal");
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&base)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .filter(|dir| dir.is_dir())
        .collect();
    dirs.sort();
    for dir in dirs.into_iter().rev() {
        let candidate = dir.join(file);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Strata models discovered from the run configs Strata writes on install.
/// A Strata update leaves profiles in older version folders, so scan all of them.
pub fn discover_strata_models(strata_dir: &Path) -> Vec<LocalModel> {
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for dir in strata_config_dirs(strata_dir) {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let is_config = path
                .file_name()
                .and_then(|n| n.to_str())
                .map(|n| n.starts_with("strata-") && n.ends_with(".json"))
                .unwrap_or(false);
            if !is_config || !path.is_file() {
                continue;
            }
            if let Some(model) = strata_model_from_config(&path) {
                if seen.insert(model.id.clone()) {
                    out.push(model);
                }
            }
        }
    }
    out
}

/// Candidate Project Maya installation folders.
pub fn maya_roots() -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    if let Ok(dir) = std::env::var("MAYA_HOME") {
        let p = PathBuf::from(dir);
        if !p.as_os_str().is_empty() {
            out.push(p);
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        for name in ["project-maya", "ProjectMaya", "Project-Maya", ".config/project-maya"] {
            out.push(PathBuf::from(&home).join(name));
        }
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        for name in ["project-maya", "ProjectMaya"] {
            out.push(PathBuf::from(&profile).join(name));
        }
    }
    out.into_iter().filter(|p| p.is_dir()).collect()
}

/// Project Maya root folder (the one that contains `maya.py` or `maya.sh`).
pub fn maya_root() -> Option<PathBuf> {
    maya_roots()
        .into_iter()
        .find(|p| p.join("maya.py").is_file() || p.join("maya.sh").is_file() || p.join("START-MAYA.bat").is_file())
}

fn is_maya_config(value: &serde_json::Value) -> bool {
    let Some(obj) = value.as_object() else {
        return false;
    };
    let has_name = obj.get("model_name").and_then(|v| v.as_str()).map(|s| !s.trim().is_empty()).unwrap_or(false);
    let has_engine = obj.get("exe").is_some() || obj.get("args").is_some();
    has_name && has_engine && (obj.get("installer").is_some() || obj.get("port").is_some() || obj.get("backend").is_some())
}

fn maya_model_from_config(cfg_path: &Path) -> Option<LocalModel> {
    let text = std::fs::read_to_string(cfg_path).ok()?;
    let value: serde_json::Value = serde_json::from_str(&text).ok()?;
    if !is_maya_config(&value) {
        return None;
    }
    let name = value
        .get("model_name")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())?
        .to_string();
    let args: Vec<String> = value
        .get("args")
        .and_then(|v| v.as_array())
        .map(|arr| arr.iter().filter_map(|item| item.as_str()).map(str::to_string).collect())
        .unwrap_or_default();
    let mut paths: Vec<PathBuf> = Vec::new();
    let flags = ["--model", "--gguf", "--pack", "--native", "--glm-pack", "--model-dir", "--tokenizer"];
    let mut i = 0;
    while i < args.len() {
        if flags.contains(&args[i].as_str()) {
            if let Some(val) = args.get(i + 1) {
                let p = PathBuf::from(val);
                if p.is_absolute() || val.contains('/') || val.contains('\\') {
                    paths.push(p);
                }
            }
            i += 2;
            continue;
        }
        i += 1;
    }
    let primary = paths
        .iter()
        .find(|p| p.is_file())
        .or_else(|| paths.iter().find(|p| p.exists()))
        .cloned()
        .unwrap_or_else(|| cfg_path.to_path_buf());
    let ready = cfg_path.is_file() && (paths.is_empty() || paths.iter().any(|p| p.exists()));
    let meta = std::fs::metadata(&primary).ok();
    Some(LocalModel {
        id: format!("maya:{}", cfg_path.file_stem().and_then(|s| s.to_str()).unwrap_or(&name)),
        name,
        format: "maya".into(),
        quant: extract_quant(&format!("{} {}", cfg_path.display(), args.join(" "))),
        size_bytes: meta.as_ref().map(|m| m.len()).unwrap_or(0),
        path: path_display(&primary),
        profile: Some(path_display(cfg_path)),
        source: "maya".into(),
        engine: "maya".into(),
        ready,
        launchable: true,
        modified_at: meta
            .and_then(|m| m.modified().ok())
            .and_then(system_time_secs),
    })
}

/// Maya models discovered from the JSON run configs Maya writes on setup.
pub fn discover_maya_models() -> Vec<LocalModel> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    for root in maya_roots() {
        dirs.push(root.clone());
        dirs.push(root.join("configs"));
    }
    let mut out: Vec<LocalModel> = Vec::new();
    let mut seen: Vec<PathBuf> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let is_json = path.extension().and_then(|e| e.to_str()).map(|e| e.eq_ignore_ascii_case("json")).unwrap_or(false);
            if !is_json || seen.contains(&path) {
                continue;
            }
            seen.push(path.clone());
            if let Some(model) = maya_model_from_config(&path) {
                out.push(model);
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Parse a GGUF split shard name like `Model-00001-of-00005.gguf`.
/// Returns `(index, total, prefix)` where index starts at 1.
fn split_shard(name: &str) -> Option<(usize, usize, String)> {
    let stem = name.strip_suffix(".gguf").or_else(|| name.strip_suffix(".GGUF"))?;
    let lower = stem.to_ascii_lowercase();
    let sep = lower.rfind("-of-")?;
    let total_str = &lower[sep + 4..];
    let total: usize = total_str.parse().ok()?;
    if total < 2 {
        return None;
    }
    let (left, idx_str) = lower[..sep].rsplit_once('-')?;
    if idx_str.is_empty() || !idx_str.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let index: usize = idx_str.parse().ok()?;
    if index < 1 || index > total {
        return None;
    }
    let prefix = &stem[..left.len()];
    Some((index, total, prefix.to_string()))
}

/// True when a GGUF file exists and, for split models, every shard is present.
pub fn gguf_files_complete(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return path.is_file();
    };
    let Some((index, total, prefix)) = split_shard(name) else {
        return path.is_file();
    };
    if index != 1 {
        return false;
    }
    let Some(dir) = path.parent() else {
        return false;
    };
    let idx_width = (|| {
        let stem = name.strip_suffix(".gguf").or_else(|| name.strip_suffix(".GGUF"))?;
        let lower = stem.to_ascii_lowercase();
        let sep = lower.rfind("-of-")?;
        lower[..sep].rsplit_once('-').map(|(_, d)| d.len())
    })()
    .unwrap_or(5);
    (1..=total).all(|i| {
        let candidate = dir.join(format!(
            "{prefix}-{i:0idx_width$}-of-{total:0idx_width$}.gguf"
        ));
        std::fs::metadata(&candidate).map(|m| m.len() > 0).unwrap_or(false)
    })
}

fn walk_gguf(root: &Path, dir: &Path, depth: usize, source: &str, out: &mut Vec<LocalModel>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        let path = entry.path();
        if ft.is_dir() {
            if SKIP_DIRS.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
                continue;
            }
            walk_gguf(root, &path, depth + 1, source, out);
        } else if ft.is_file() {
            if !name.to_ascii_lowercase().ends_with(".gguf") {
                continue;
            }
            if name.to_ascii_lowercase().starts_with("mmproj") {
                continue;
            }
            // Only list the first shard of a split GGUF as the model entry.
            if let Some((index, _, _)) = split_shard(&name) {
                if index > 1 {
                    continue;
                }
            }
            let meta = entry.metadata().ok();
            let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
            let modified_at = meta
                .as_ref()
                .and_then(|m| m.modified().ok())
                .and_then(system_time_secs);
            let rel = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(&name)
                .to_string();
            let complete = gguf_files_complete(&path);
            out.push(LocalModel {
                id: format!("gguf:{rel}"),
                name: stem.clone(),
                format: "gguf".into(),
                quant: extract_quant(&stem),
                size_bytes: size,
                path: path_display(&path),
                profile: None,
                source: source.into(),
                engine: "llama.cpp".into(),
                ready: complete,
                launchable: complete,
                modified_at,
            });
        }
    }
}

/// Standalone GGUF files under `models_dir` (LocModel style).
pub fn scan_gguf_models(models_dir: &Path, source: &str) -> Vec<LocalModel> {
    let mut out = Vec::new();
    if models_dir.is_dir() {
        walk_gguf(models_dir, models_dir, 0, source, &mut out);
    }
    out.sort_by(|a, b| b.size_bytes.cmp(&a.size_bytes).then_with(|| a.name.cmp(&b.name)));
    out
}

fn source_rank(source: &str) -> u8 {
    match source {
        "strata" => 0,
        "maya" => 1,
        "locmodel" => 2,
        "custom" => 3,
        "manual" => 4,
        _ => 5,
    }
}

/// Combine Strata models and LocModel-style GGUF scanning into one library.
pub fn scan_library(models_dir: Option<&Path>, strata_dir: Option<&Path>, gguf_source: &str) -> ModelScan {
    let mut models = Vec::new();
    if let Some(dir) = strata_dir {
        models.extend(discover_strata_models(dir));
    }
    if let Some(dir) = models_dir {
        models.extend(scan_gguf_models(dir, gguf_source));
    }
    models.sort_by(|a, b| {
        b.ready
            .cmp(&a.ready)
            .then_with(|| source_rank(&a.source).cmp(&source_rank(&b.source)))
            .then_with(|| b.size_bytes.cmp(&a.size_bytes))
            .then_with(|| a.name.cmp(&b.name))
    });
    ModelScan {
        models_dir: models_dir.map(path_display),
        locmodel_dir: None,
        strata_dir: strata_dir.map(path_display),
        selected_id: None,
        models,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finestar-models-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write(path: &Path, bytes: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, bytes).unwrap();
    }

    #[test]
    fn recognises_quantisations_longest_match_first() {
        assert_eq!(extract_quant("Qwen4-35B-A3B-PLE-Q8_0.gguf").as_deref(), Some("Q8_0"));
        assert_eq!(extract_quant("qwen3.8-coder-7b-Q4_K_M.gguf").as_deref(), Some("Q4_K_M"));
        assert_eq!(extract_quant("llama-3.3-8b-instruct-UD-Q4_K_XL.gguf").as_deref(), Some("UD-Q4_K_XL"));
        assert_eq!(extract_quant("bge-m3-F16.gguf").as_deref(), Some("F16"));
        assert_eq!(extract_quant("qwen4-35b-a3b-compact"), None);
    }

    #[test]
    fn reads_models_dir_from_locmodel_settings() {
        let root = temp("locmodel");
        write(&root.join("settings.json"), br#"{"models_dir":"D:\\AI-Models","port":8686}"#);
        assert_eq!(
            locmodel_models_dir(&root),
            Some(PathBuf::from(r"D:\AI-Models"))
        );
        write(&root.join("settings.json"), br#"{"models_dir":"   "}"#);
        assert_eq!(locmodel_models_dir(&root), None);
        assert_eq!(locmodel_models_dir(&root.join("missing")), None);
    }

    #[test]
    fn scans_gguf_models_and_skips_non_chat_assets() {
        let root = temp("gguf");
        write(&root.join("Qwen3-8B-Q4_K_M.gguf"), b"1234");
        write(&root.join("sub/Llama-3-Q8_0.gguf"), b"123456");
        write(&root.join("sub/mmproj-vision.gguf"), b"123");
        write(&root.join("image/qwen-image-Q4_K.gguf"), b"1");
        write(&root.join("strata/models/x/Qwen4-35B-A3B-PLE-Q8_0.gguf"), b"1");
        write(&root.join("notes.txt"), b"x");

        let models = scan_gguf_models(&root, "locmodel");
        let names: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["Llama-3-Q8_0", "Qwen3-8B-Q4_K_M"]);
        assert_eq!(models[0].size_bytes, 6);
        assert_eq!(models[0].quant.as_deref(), Some("Q8_0"));
        assert_eq!(models[0].format, "gguf");
        assert_eq!(models[0].source, "locmodel");
        assert_eq!(models[0].id, "gguf:sub/Llama-3-Q8_0.gguf");
        assert_eq!(models[0].engine, "llama.cpp");
        assert!(models[0].launchable);
    }

    #[test]
    fn discovers_strata_models_from_run_configs() {
        let root = temp("strata");
        let model_root = root.join("models/qwen4-35b-a3b");
        let compact = model_root.join("main/compact/Compact.gguf");
        let ple = model_root.join("Qwen4-35B-A3B-PLE-Q8_0.gguf");
        let archive = model_root.join("Qwen4-35B-A3B-Compact.strata");
        write(&compact, &[0u8; 32]);
        write(&ple, &[0u8; 64]);
        write(&archive, &[0u8; 128]);

        let strata_dir = root.join("stratadata");
        let config = serde_json::json!({
            "model_name": "qwen4-35b-a3b-compact",
            "args": [
                "--pack", root.join("models/qwen4-35b-a3b/main/compact/pack").to_string_lossy(),
                "--native", compact.to_string_lossy(),
                "--ple-gguf", ple.to_string_lossy(),
                "--expert-profile", root.join("models/qwen4-35b-a3b/main/compact/profile.bin").to_string_lossy(),
                "--vision", "--spec", "2"
            ]
        });
        let cfg_path = strata_dir.join("terminal/current/strata-qwen4-35b-a3b-compact.json");
        write(&cfg_path, serde_json::to_string(&config).unwrap().as_bytes());

        let models = discover_strata_models(&strata_dir);
        assert_eq!(models.len(), 1);
        let m = &models[0];
        assert_eq!(m.id, "strata:qwen4-35b-a3b-compact");
        assert_eq!(m.format, "strata");
        assert_eq!(m.quant.as_deref(), Some("Q8_0"));
        assert_eq!(m.size_bytes, 32 + 64 + 128);
        assert!(m.path.ends_with("Qwen4-35B-A3B-Compact.strata"), "path was {}", m.path);
        assert!(m.profile.as_deref().unwrap_or("").ends_with("strata-qwen4-35b-a3b-compact.json"));
        assert!(m.ready);
        assert!(m.launchable);
        assert_eq!(m.source, "strata");
    }

    #[test]
    fn incomplete_strata_model_is_not_ready() {
        let root = temp("strata-incomplete");
        let strata_dir = root.join("stratadata");
        let config = serde_json::json!({
            "model_name": "half",
            "args": ["--native", root.join("models/half/Compact.gguf").to_string_lossy()]
        });
        write(
            &strata_dir.join("terminal/current/strata-half.json"),
            serde_json::to_string(&config).unwrap().as_bytes(),
        );
        let models = discover_strata_models(&strata_dir);
        assert_eq!(models.len(), 1);
        assert!(!models[0].ready);
    }

    #[test]
    fn library_lists_ready_models_first() {
        let root = temp("library");
        write(&root.join("models/a-smaller-Q4_K_M.gguf"), b"12");
        write(&root.join("models/qwen4-35b-a3b/Compact.gguf"), &[0u8; 16]);
        let strata_dir = root.join("stratadata");
        let config = serde_json::json!({
            "model_name": "strata-big",
            "args": ["--native", root.join("models/qwen4-35b-a3b/Compact.gguf").to_string_lossy()]
        });
        write(
            &strata_dir.join("terminal/current/strata-strata-big.json"),
            serde_json::to_string(&config).unwrap().as_bytes(),
        );

        let scan = scan_library(Some(&root.join("models")), Some(&strata_dir), "locmodel");
        assert_eq!(scan.models[0].id, "strata:strata-big");
        assert!(scan.models.iter().any(|m| m.id == "gguf:a-smaller-Q4_K_M.gguf"));
        assert!(scan.models.iter().any(|m| m.id == "gguf:qwen4-35b-a3b/Compact.gguf"));
        assert_eq!(scan.selected_id, None);
        assert_eq!(scan.models_dir.as_deref(), Some(path_display(&root.join("models")).as_str()));
    }
}
