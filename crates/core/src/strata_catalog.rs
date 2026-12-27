//! Strata-optimized model catalog.
//!
//! The list mirrors LocModel's "download Strata-specific model" menu: each
//! entry maps to a Strata installer family/model pair. The actual multi-file
//! download, verification, packing and run-config generation are delegated to
//! the installed Strata CLI (`setup.py --output jsonl`).

use crate::downloads::{DownloadJob, DownloadManager, DownloadState};
use crate::models;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};

const GB: u64 = 1_073_741_824;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StrataModel {
    pub id: String,
    pub display_name: String,
    /// Strata installer `--family` value.
    pub family: String,
    /// Strata installer `--model` value.
    pub model: String,
    pub quant: String,
    pub size_bytes: u64,
    pub min_vram_gb: u32,
    /// Required system RAM in GB; 0 when the UI should hide the RAM figure.
    pub min_ram_gb: u32,
    pub description: String,
    pub recommended: bool,
}

fn model(
    id: &str,
    display_name: &str,
    family: &str,
    model: &str,
    quant: &str,
    size_gb: u64,
    min_vram_gb: u32,
    min_ram_gb: u32,
    recommended: bool,
    description: &str,
) -> StrataModel {
    StrataModel {
        id: id.into(),
        display_name: display_name.into(),
        family: family.into(),
        model: model.into(),
        quant: quant.into(),
        size_bytes: size_gb * GB,
        min_vram_gb,
        min_ram_gb,
        description: description.into(),
        recommended,
    }
}

/// All Strata-optimized models, in the same order as LocModel's menu.
pub fn models() -> Vec<StrataModel> {
    vec![
        model(
            "strata-qwen4-35b-a3b-compact",
            "Qwen4-35B-A3B · Compact",
            "qwen4-35b-a3b",
            "Compact",
            "Compact",
            23,
            8,
            0,
            true,
            "紧凑版 Strata 优化模型，适合 8 GB 显存起的设备。",
        ),
        model(
            "strata-qwen4-35b-a3b-balanced",
            "Qwen4-35B-A3B · Balanced",
            "qwen4-35b-a3b",
            "Balanced",
            "Balanced",
            34,
            16,
            0,
            false,
            "平衡版 Strata 优化模型，适合 16 GB 显存起的设备。",
        ),
        model(
            "strata-qwen4-35b-a3b-ultra",
            "Qwen4-35B-A3B · Ultra",
            "qwen4-35b-a3b",
            "Ultra",
            "Ultra",
            40,
            24,
            0,
            false,
            "质量最好的 Strata 优化版本，适合 24 GB 显存起的设备。",
        ),
        model(
            "strata-qwen36-ud-q4_k_xl",
            "Qwen3.6-35B-A3B · UD-Q4_K_XL",
            "qwen36",
            "UD-Q4_K_XL",
            "UD-Q4_K_XL",
            23,
            6,
            32,
            false,
            "4-bit 动态量化，体积最小。",
        ),
        model(
            "strata-qwen36-ud-q6_k_xl",
            "Qwen3.6-35B-A3B · UD-Q6_K_XL",
            "qwen36",
            "UD-Q6_K_XL",
            "UD-Q6_K_XL",
            33,
            8,
            44,
            false,
            "6-bit 动态量化，更接近完整模型。",
        ),
        model(
            "strata-qwen36-q8_0",
            "Qwen3.6-35B-A3B · Q8_0",
            "qwen36",
            "Q8_0",
            "Q8_0",
            38,
            12,
            52,
            false,
            "8-bit 量化，最接近完整模型。",
        ),
        model(
            "strata-qwen-q2_0",
            "Qwen3.8-Flash-Next · Q2_0",
            "qwen",
            "Q2_0",
            "Q2_0",
            66,
            12,
            48,
            false,
            "2-bit 量化，体积最小，适合 12 GB 显存、48 GB 以上内存。",
        ),
        model(
            "strata-qwen-iq3_xxs",
            "Qwen3.8-Flash-Next · IQ3_XXS",
            "qwen",
            "IQ3_XXS",
            "IQ3_XXS",
            76,
            16,
            64,
            false,
            "3-bit 量化，质量更好，适合 16 GB 显存、64 GB 以上内存。",
        ),
        model(
            "strata-deepseek41-iq1_s",
            "DeepSeek-V4.1-Flash-1214 · GSQ-RCO IQ1_S",
            "deepseek41",
            "GSQ-RCO-IQ1_S",
            "GSQ-RCO-IQ1_S",
            208,
            12,
            64,
            false,
            "GSQ-RCO IQ1_S（1.50 bpw，5 分片，含 Engram、DSpark-3 与视觉；12–24 GB 显存 + 96–128 GB 内存，默认均衡版）。",
        ),
        model(
            "strata-deepseek41-iq1_m",
            "DeepSeek-V4.1-Flash-1214 · GSQ-RCO IQ1_M",
            "deepseek41",
            "GSQ-RCO-IQ1_M",
            "GSQ-RCO-IQ1_M",
            224,
            16,
            128,
            false,
            "GSQ-RCO IQ1_M（1.75 bpw，5 分片，含 Engram、DSpark-3 与视觉；16–32 GB 显存 + 128 GB 内存，高精度版）。",
        ),
        model(
            "strata-deepseek41-iq2_xxs",
            "DeepSeek-V4.1-Flash-1214 · GSQ-RCO IQ2_XXS",
            "deepseek41",
            "GSQ-RCO-IQ2_XXS",
            "GSQ-RCO-IQ2_XXS",
            241,
            24,
            128,
            false,
            "GSQ-RCO IQ2_XXS（2.00 bpw，5 分片，含 Engram、DSpark-3 与视觉；24–32 GB 显存 + 128–192 GB 内存，日常主力版）。",
        ),
    ]
}

pub fn find(id: &str) -> Option<StrataModel> {
    current_models().into_iter().find(|m| m.id == id)
}

impl StrataModel {
    /// Folder Strata creates under `<models_dir>/models` for this model.
    pub fn target_folder(&self) -> String {
        match self.family.as_str() {
            "qwen4-35b-a3b" => "qwen4-35b-a3b".into(),
            "qwen36" => format!("qwen36-{}", self.model),
            "deepseek41" => "deepseek41".into(),
            _ => self.model.clone(),
        }
    }

    /// Whether a Strata run config's `model_name` belongs to this catalog entry.
    pub fn matches_config_name(&self, name: &str) -> bool {
        let name = name.trim().to_ascii_lowercase();
        let model = self.model.to_ascii_lowercase();
        match self.family.as_str() {
            "qwen4-35b-a3b" => name.contains("qwen4-35b-a3b") && name.ends_with(&format!("-{model}")),
            "qwen36" => {
                name.ends_with(&format!("qwen3.6-35b-a3b-{model}"))
                    || name.contains(&format!("qwen36-{model}"))
            }
            "qwen" => name.ends_with(&format!("qwen3.8-flash-next-{model}")),
            "deepseek41" => {
                name.ends_with(&format!("deepseek-v4.1-flash-{model}"))
                    || name.ends_with(&format!("deepseek-v4.1-flash-1214-{model}"))
            }
            _ => {
                name == model
                    || name.ends_with(&format!("-{model}"))
                    || (name.contains(&self.family.to_ascii_lowercase())
                        && name.ends_with(&model))
            }
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CatalogCache {
    updated_at: i64,
    models: Vec<StrataModel>,
}

static CURRENT: OnceLock<RwLock<Vec<StrataModel>>> = OnceLock::new();

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn merge_models(extra: Vec<StrataModel>) -> Vec<StrataModel> {
    let mut out = models();
    for item in extra {
        let exists = out.iter().any(|m| {
            m.family.eq_ignore_ascii_case(&item.family) && m.model.eq_ignore_ascii_case(&item.model)
        });
        if !exists && !out.iter().any(|m| m.id == item.id) {
            out.push(item);
        }
    }
    out
}

fn set_current(list: Vec<StrataModel>) {
    if let Some(lock) = CURRENT.get() {
        *lock.write().unwrap_or_else(|e| e.into_inner()) = list;
    } else {
        let _ = CURRENT.set(RwLock::new(list));
    }
}

fn current_models() -> Vec<StrataModel> {
    CURRENT
        .get()
        .map(|lock| lock.read().unwrap_or_else(|e| e.into_inner()).clone())
        .unwrap_or_else(models)
}

pub fn cache_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("strata_models.json")
}

/// Load the previous local cache (if any) and merge it with the built-in list.
pub fn init_cache(path: &Path) {
    let cached: Vec<StrataModel> = std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<CatalogCache>(&b).ok())
        .map(|c| c.models)
        .unwrap_or_default();
    set_current(merge_models(cached));
}

fn sanitize_id_part(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' {
            out.push(ch.to_ascii_lowercase());
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

fn parse_catalog_rows(raw: &str) -> Result<Vec<StrataModel>, String> {
    let rows: Vec<serde_json::Value> = serde_json::from_str(raw)
        .map_err(|e| format!("Strata 模型目录格式错误：{e}"))?;
    let mut out = Vec::new();
    for row in rows {
        let get_str = |key: &str| {
            row.get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string()
        };
        let family = get_str("family");
        let model = get_str("model");
        if family.is_empty() || model.is_empty() {
            continue;
        }
        if row.get("offered").and_then(|v| v.as_bool()) == Some(false) {
            continue;
        }
        let title = {
            let t = get_str("family_title");
            if t.is_empty() { family.clone() } else { t }
        };
        let download_gb = row.get("download_gb").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let need_vram = row.get("need_vram_gb").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let need_ram = row.get("need_ram_gb").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let about = get_str("about");
        out.push(StrataModel {
            id: format!("strata-{}-{}", sanitize_id_part(&family), sanitize_id_part(&model)),
            display_name: format!("{title} · {model}"),
            family,
            model: model.clone(),
            quant: model,
            size_bytes: (download_gb.max(0.0) * 1_000_000_000.0).round() as u64,
            min_vram_gb: if need_vram > 0.0 { need_vram.ceil() as u32 } else { 0 },
            min_ram_gb: if need_ram > 0.0 { need_ram.ceil() as u32 } else { 0 },
            description: about,
            recommended: row.get("recommended").and_then(|v| v.as_bool()).unwrap_or(false),
        });
    }
    if out.is_empty() {
        return Err("Strata 模型目录为空".into());
    }
    Ok(out)
}

const CATALOG_SCRIPT: &str = r#"
import sys, os, json, dataclasses
root = sys.argv[1]
sys.path.insert(0, root)
sys.path.insert(0, os.path.join(root, 'tools'))
from strata_cli.launch.catalog import Catalog
cat = Catalog(src=root, root=root)
hw = {'ram_gb': 64.0, 'gpus': [], 'disk_free_gb': None, 'os': 'Windows', 'cpu': {'avx2': True}}
rows = cat.rows(hw=hw)
out = []
for r in rows:
    d = dataclasses.asdict(r)
    out.append({k: d.get(k) for k in ('family','family_title','model','id','about','download_gb','need_vram_gb','need_ram_gb','offered','recommended')})
print(json.dumps(out, ensure_ascii=False))
"#;

/// Refresh the local cache once from the installed Strata catalog.
/// A failed refresh keeps the current cache untouched.
pub fn refresh_cache(path: &Path, strata_bin: &str, engines_root: Option<&Path>) -> Result<usize, String> {
    let resolved = crate::providers::strata::resolve_bin_in(strata_bin, engines_root);
    let root = crate::downloads::find_strata_root(&resolved)
        .ok_or_else(|| "未找到 Strata 安装".to_string())?;
    let python = crate::downloads::find_strata_python(&root)
        .ok_or_else(|| "未找到 Strata 的 Python 运行环境".to_string())?;
    let mut cmd = std::process::Command::new(python);
    cmd.arg("-c")
        .arg(CATALOG_SCRIPT)
        .arg(&root)
        .current_dir(&root)
        .env("PYTHONUTF8", "1")
        .env("PYTHONNOUSERSITE", "1")
        .env_remove("PYTHONHOME")
        .env_remove("PYTHONPATH")
        .stdin(std::process::Stdio::null());
    for (key, value) in crate::downloads::proxy_env_vars() {
        cmd.env(key, value);
    }
    crate::process::std_no_window(&mut cmd);
    let output = cmd.output().map_err(|e| format!("无法启动 Strata 目录读取：{e}"))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr);
        let tail: String = err.trim().chars().rev().take(300).collect::<String>().chars().rev().collect();
        return Err(format!("读取 Strata 模型目录失败：{tail}"));
    }
    let raw = String::from_utf8_lossy(&output.stdout);
    let rows = parse_catalog_rows(raw.trim())?;
    let merged = merge_models(rows);
    let cache = CatalogCache { updated_at: now_secs(), models: merged.clone() };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("无法创建缓存目录：{e}"))?;
    }
    let tmp = path.with_extension("json.tmp");
    let bytes = serde_json::to_vec_pretty(&cache).map_err(|e| format!("无法序列化缓存：{e}"))?;
    std::fs::write(&tmp, bytes).map_err(|e| format!("无法写入缓存：{e}"))?;
    if std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(path);
        std::fs::rename(&tmp, path).map_err(|e| format!("无法保存缓存：{e}"))?;
    }
    let count = merged.len();
    set_current(merged);
    Ok(count)
}

/// Strata catalog entry joined with its installed / download state for the UI.
#[derive(Debug, Clone, Serialize)]
pub struct StrataItem {
    #[serde(flatten)]
    pub model: StrataModel,
    pub installed: bool,
    pub dest_path: String,
    pub job: Option<DownloadJob>,
}

pub fn items(
    models_dir: Option<&Path>,
    downloads: &DownloadManager,
    strata_dir: Option<&Path>,
) -> Vec<StrataItem> {
    let local = strata_dir.map(models::discover_strata_models).unwrap_or_default();
    current_models()
        .into_iter()
        .map(|model| {
            let job = downloads.job(&model.id);
            let job_ready = job
                .as_ref()
                .map(|j| j.state == DownloadState::Ready)
                .unwrap_or(false);
            let config_ready = local
                .iter()
                .any(|m| m.ready && model.matches_config_name(&m.name));
            let dest = models_dir.map(|dir| dir.join("models"));
            StrataItem {
                dest_path: dest.map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
                installed: job_ready || config_ready,
                job,
                model,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_eleven_unique_entries_with_valid_strata_fields() {
        let all = models();
        assert_eq!(all.len(), 11);
        for (i, m) in all.iter().enumerate() {
            assert!(!m.id.is_empty());
            assert!(!m.family.is_empty());
            assert!(!m.model.is_empty());
            assert!(m.size_bytes > 10 * GB);
            assert!(m.min_vram_gb > 0);
            for other in &all[i + 1..] {
                assert_ne!(m.id, other.id, "duplicate strata id {}", m.id);
            }
        }
    }

    #[test]
    fn matches_known_strata_config_model_names() {
        let compact = find("strata-qwen4-35b-a3b-compact").unwrap();
        assert!(compact.matches_config_name("qwen4-35b-a3b-compact"));
        assert!(!compact.matches_config_name("qwen4-35b-a3b-ultra"));
        assert!(!compact.matches_config_name("qwen4-35b-a3b"));

        let q4 = find("strata-qwen36-ud-q4_k_xl").unwrap();
        assert!(q4.matches_config_name("qwen3.6-35b-a3b-ud-q4_k_xl"));
        assert!(q4.matches_config_name("qwen36-ud-q4_k_xl"));
        assert!(!q4.matches_config_name("qwen3.6-35b-a3b-q8_0"));

        let q2 = find("strata-qwen-q2_0").unwrap();
        assert!(q2.matches_config_name("qwen3.8-flash-next-q2_0"));
        assert!(!q2.matches_config_name("qwen3.8-flash-next-iq3_xxs"));

        let ds = find("strata-deepseek41-iq1_s").unwrap();
        assert!(ds.matches_config_name("deepseek-v4.1-flash-gsq-rco-iq1_s"));
        assert!(!ds.matches_config_name("deepseek-v4.1-flash-gsq-rco-iq1_m"));
        assert_eq!(ds.target_folder(), "deepseek41");
    }
}
