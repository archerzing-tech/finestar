//! Built-in downloadable model catalog.
//!
//! Every entry points at a single-file GGUF on Hugging Face. Downloads go
//! through the configured `hf_endpoint` (default `https://hf-mirror.com`) and
//! fall back to the official host. Sizes are approximate display values; the
//! download manager replaces them with the real `Content-Length` once a
//! transfer starts.

use crate::downloads::{DownloadJob, DownloadManager};
use serde::Serialize;
use std::path::Path;

const MB: u64 = 1_048_576;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CatalogModel {
    pub id: String,
    pub display_name: String,
    pub family: String,
    pub params: String,
    pub quant: String,
    /// File name inside the Hugging Face repository.
    pub file_name: String,
    /// Hugging Face repo id (`owner/name`).
    pub repo: String,
    pub size_bytes: u64,
    pub license: String,
    pub source_url: String,
    pub capabilities: Vec<String>,
    pub context_length: u32,
    pub min_ram_gb: u32,
    pub recommended_ram_gb: u32,
    pub description: String,
    pub recommended: bool,
    #[serde(skip)]
    pub sha256: Option<String>,
}

fn model(
    id: &str,
    display_name: &str,
    family: &str,
    params: &str,
    repo: &str,
    file_name: &str,
    size_bytes: u64,
    license: &str,
    capabilities: &[&str],
    context_length: u32,
    min_ram_gb: u32,
    recommended_ram_gb: u32,
    recommended: bool,
    description: &str,
) -> CatalogModel {
    CatalogModel {
        id: id.into(),
        display_name: display_name.into(),
        family: family.into(),
        params: params.into(),
        quant: "Q4_K_M".into(),
        file_name: file_name.into(),
        repo: repo.into(),
        size_bytes,
        license: license.into(),
        source_url: format!("https://huggingface.co/{repo}"),
        capabilities: capabilities.iter().map(|s| (*s).into()).collect(),
        context_length,
        min_ram_gb,
        recommended_ram_gb,
        description: description.into(),
        recommended,
        sha256: None,
    }
}

/// All downloadable models, recommended/smaller ones first.
pub fn models() -> Vec<CatalogModel> {
    vec![
        model(
            "qwen3-8b-q4_k_m",
            "Qwen3 8B",
            "Qwen3",
            "8B",
            "unsloth/Qwen3-8B-GGUF",
            "Qwen3-8B-Q4_K_M.gguf",
            5_030 * MB,
            "Apache-2.0",
            &["中文", "代码", "推理", "工具调用"],
            40_960,
            8,
            12,
            true,
            "通义千问 Qwen3 8B，通用能力与中文表现均衡，适合 12GB 以上显存/内存。",
        ),
        model(
            "qwen2.5-7b-instruct-q4_k_m",
            "Qwen2.5 7B Instruct",
            "Qwen2.5",
            "7B",
            "unsloth/Qwen2.5-7B-Instruct-GGUF",
            "Qwen2.5-7B-Instruct-Q4_K_M.gguf",
            4_680 * MB,
            "Apache-2.0",
            &["中文", "代码", "工具调用"],
            32_768,
            8,
            12,
            true,
            "经典的 7B 指令模型，体积小、兼容性好，适合入门与日常问答。",
        ),
        model(
            "qwen2.5-coder-7b-instruct-q4_k_m",
            "Qwen2.5 Coder 7B Instruct",
            "Qwen2.5-Coder",
            "7B",
            "unsloth/Qwen2.5-Coder-7B-Instruct-GGUF",
            "Qwen2.5-Coder-7B-Instruct-Q4_K_M.gguf",
            4_680 * MB,
            "Apache-2.0",
            &["中文", "代码", "补全"],
            32_768,
            8,
            12,
            true,
            "面向代码生成与补全的 7B 模型，适合本地编程助手。",
        ),
        model(
            "llama-3.2-3b-instruct-q4_k_m",
            "Llama 3.2 3B Instruct",
            "Llama 3.2",
            "3B",
            "unsloth/Llama-3.2-3B-Instruct-GGUF",
            "Llama-3.2-3B-Instruct-Q4_K_M.gguf",
            2_020 * MB,
            "Llama 3.2 Community",
            &["英文", "轻量", "摘要"],
            131_072,
            4,
            6,
            false,
            "轻量 3B 模型，下载快、内存占用低，适合低配设备或快速体验。",
        ),
        model(
            "deepseek-r1-distill-qwen-7b-q4_k_m",
            "DeepSeek R1 Distill Qwen 7B",
            "DeepSeek R1",
            "7B",
            "unsloth/DeepSeek-R1-Distill-Qwen-7B-GGUF",
            "DeepSeek-R1-Distill-Qwen-7B-Q4_K_M.gguf",
            4_680 * MB,
            "MIT",
            &["中文", "推理", "数学"],
            65_536,
            8,
            12,
            false,
            "基于 Qwen2.5 蒸馏的 R1 推理模型，擅长数学与分步推理。",
        ),
        model(
            "llama-3.1-8b-instruct-q4_k_m",
            "Llama 3.1 8B Instruct",
            "Llama 3.1",
            "8B",
            "unsloth/Llama-3.1-8B-Instruct-GGUF",
            "Llama-3.1-8B-Instruct-Q4_K_M.gguf",
            4_920 * MB,
            "Llama 3.1 Community",
            &["英文", "长上下文", "工具调用"],
            131_072,
            8,
            12,
            false,
            "Meta Llama 3.1 8B 指令模型，英文与长上下文表现稳定。",
        ),
        model(
            "deepseek-r1-distill-llama-8b-q4_k_m",
            "DeepSeek R1 Distill Llama 8B",
            "DeepSeek R1",
            "8B",
            "unsloth/DeepSeek-R1-Distill-Llama-8B-GGUF",
            "DeepSeek-R1-Distill-Llama-8B-Q4_K_M.gguf",
            4_920 * MB,
            "MIT",
            &["英文", "推理", "数学"],
            65_536,
            8,
            12,
            false,
            "基于 Llama 3.1 蒸馏的 R1 推理模型，英文推理能力较强。",
        ),
        model(
            "gemma-3-12b-it-q4_k_m",
            "Gemma 3 12B Instruct",
            "Gemma 3",
            "12B",
            "unsloth/gemma-3-12b-it-GGUF",
            "gemma-3-12b-it-Q4_K_M.gguf",
            7_300 * MB,
            "Gemma Terms of Use",
            &["多语言", "视觉", "长上下文"],
            131_072,
            12,
            16,
            false,
            "Google Gemma 3 12B 指令模型，支持多语言与图文输入。",
        ),
        model(
            "qwen2.5-14b-instruct-q4_k_m",
            "Qwen2.5 14B Instruct",
            "Qwen2.5",
            "14B",
            "unsloth/Qwen2.5-14B-Instruct-GGUF",
            "Qwen2.5-14B-Instruct-Q4_K_M.gguf",
            9_000 * MB,
            "Apache-2.0",
            &["中文", "代码", "工具调用"],
            32_768,
            16,
            24,
            false,
            "更强的 14B 中文指令模型，适合 24GB 显存/内存以上的机器。",
        ),
        model(
            "qwen3-14b-q4_k_m",
            "Qwen3 14B",
            "Qwen3",
            "14B",
            "unsloth/Qwen3-14B-GGUF",
            "Qwen3-14B-Q4_K_M.gguf",
            9_000 * MB,
            "Apache-2.0",
            &["中文", "代码", "推理", "工具调用"],
            40_960,
            16,
            24,
            false,
            "Qwen3 14B 兼顾推理与通用对话，适合 24GB 级设备。",
        ),
        model(
            "qwen3-30b-a3b-q4_k_m",
            "Qwen3 30B-A3B (MoE)",
            "Qwen3",
            "30B-A3B",
            "unsloth/Qwen3-30B-A3B-GGUF",
            "Qwen3-30B-A3B-Q4_K_M.gguf",
            18_600 * MB,
            "Apache-2.0",
            &["中文", "代码", "推理", "MoE"],
            40_960,
            24,
            32,
            false,
            "Qwen3 30B MoE 模型，激活参数少、生成速度快，适合大内存/显存设备。",
        ),
        model(
            "qwen3-coder-30b-a3b-instruct-q4_k_m",
            "Qwen3 Coder 30B-A3B Instruct",
            "Qwen3-Coder",
            "30B-A3B",
            "unsloth/Qwen3-Coder-30B-A3B-Instruct-GGUF",
            "Qwen3-Coder-30B-A3B-Instruct-Q4_K_M.gguf",
            18_600 * MB,
            "Apache-2.0",
            &["代码", "工具调用", "MoE"],
            262_144,
            24,
            32,
            false,
            "Qwen3 Coder MoE 模型，面向大型代码库与 agent 编程场景。",
        ),
    ]
}

pub fn find(id: &str) -> Option<CatalogModel> {
    models().into_iter().find(|m| m.id == id)
}

/// Directory name used inside the models folder for a catalog model.
pub fn dir_name(model: &CatalogModel) -> String {
    let safe: String = model
        .id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '-' })
        .collect();
    if safe.is_empty() {
        "model".into()
    } else {
        safe
    }
}

/// Candidate download URLs for a catalog model, most preferred first.
pub fn download_urls(model: &CatalogModel, hf_endpoint: &str) -> Vec<String> {
    let path = format!("{}/resolve/main/{}?download=true", model.repo, model.file_name);
    let mut bases: Vec<String> = Vec::new();
    let mut push = |raw: &str| {
        let base = raw.trim().trim_end_matches('/').to_string();
        if !base.is_empty() && !bases.iter().any(|b| b == &base) {
            bases.push(base);
        }
    };
    let explicit = hf_endpoint.trim();
    if !explicit.is_empty() {
        push(explicit);
    }
    if let Some(endpoint) = crate::accel::effective_hf_endpoint(crate::accel::DEFAULT_HF_ENDPOINT) {
        push(&endpoint);
    }
    push("https://huggingface.co");
    bases.into_iter().map(|base| format!("{base}/{path}")).collect()
}

/// Catalog entry joined with its on-disk / download state for the UI.
#[derive(Debug, Clone, Serialize)]
pub struct CatalogItem {
    #[serde(flatten)]
    pub model: CatalogModel,
    pub installed: bool,
    pub dest_path: String,
    pub job: Option<DownloadJob>,
}

/// Build the catalog view for `models_dir`, attaching installed status and any
/// persisted download job.
pub fn items(models_dir: Option<&Path>, downloads: &DownloadManager) -> Vec<CatalogItem> {
    models()
        .into_iter()
        .map(|model| {
            let dest = models_dir.map(|dir| dir.join(dir_name(&model)).join(&model.file_name));
            let installed = dest.as_deref().map(|d| d.is_file()).unwrap_or(false);
            let job = downloads.job(&model.id);
            CatalogItem {
                dest_path: dest.map(|d| d.to_string_lossy().into_owned()).unwrap_or_default(),
                installed,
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
    fn catalog_has_unique_ids_and_sane_sizes() {
        let all = models();
        assert!(all.len() >= 8);
        for (i, m) in all.iter().enumerate() {
            assert!(!m.id.is_empty());
            assert!(!m.file_name.is_empty());
            assert!(m.file_name.ends_with(".gguf"));
            assert!(m.size_bytes > 500 * MB);
            assert!(m.repo.contains('/'));
            for other in &all[i + 1..] {
                assert_ne!(m.id, other.id, "duplicate catalog id {}", m.id);
            }
        }
    }

    #[test]
    fn download_urls_follow_endpoint_then_fallback() {
        let m = find("qwen3-8b-q4_k_m").unwrap();
        let urls = download_urls(&m, "https://hf-mirror.com");
        assert_eq!(
            urls[0],
            "https://hf-mirror.com/unsloth/Qwen3-8B-GGUF/resolve/main/Qwen3-8B-Q4_K_M.gguf?download=true"
        );
        assert!(urls.iter().any(|u| u.starts_with("https://huggingface.co/")));
        let official = download_urls(&m, "https://huggingface.co");
        assert!(official[0].starts_with("https://huggingface.co/"));
    }
}
