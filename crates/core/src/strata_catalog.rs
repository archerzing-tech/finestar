//! Strata-optimized model catalog.
//!
//! The list mirrors LocModel's "download Strata-specific model" menu: each
//! entry maps to a Strata installer family/model pair. The actual multi-file
//! download, verification, packing and run-config generation are delegated to
//! the installed Strata CLI (`setup.py --output jsonl`).

use crate::downloads::{DownloadJob, DownloadManager, DownloadState};
use crate::models;
use serde::Serialize;
use std::path::Path;

const GB: u64 = 1_073_741_824;

#[derive(Debug, Clone, Serialize, PartialEq)]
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
    ]
}

pub fn find(id: &str) -> Option<StrataModel> {
    models().into_iter().find(|m| m.id == id)
}

impl StrataModel {
    /// Folder Strata creates under `<models_dir>/models` for this model.
    pub fn target_folder(&self) -> String {
        match self.family.as_str() {
            "qwen4-35b-a3b" => "qwen4-35b-a3b".into(),
            "qwen36" => format!("qwen36-{}", self.model),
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
            _ => false,
        }
    }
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
    models()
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
    fn catalog_has_eight_unique_entries_with_valid_strata_fields() {
        let all = models();
        assert_eq!(all.len(), 8);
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
    }
}
