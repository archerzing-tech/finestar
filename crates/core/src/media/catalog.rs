use serde::Serialize;
use std::path::{Path, PathBuf};

use crate::downloads::DownloadManager;

pub const LATEST_ENGINE_VERSION: &str = "0.5.25";

#[derive(Debug, Clone, Serialize)]
pub struct MediaModel {
    pub id: &'static str,
    pub display_name: &'static str,
    pub role: &'static str,
    pub filename: &'static str,
    pub subdir: &'static str,
    pub repo: &'static str,
    pub revision: &'static str,
    pub subpath: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    pub precision: &'static str,
    pub min_vram_gb: u32,
    pub min_arch: Option<&'static str>,
    pub recommended: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaBundle {
    pub id: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
    pub purpose: &'static str,
    pub model_ids: &'static [&'static str],
    pub min_vram_gb: u32,
    pub recommended: bool,
}

const REV_H3: &str = "4b53a35191437de05370da548e59aeabe2a5a09a";
const REV_H3_IMAGE: &str = "bacff39403ac8e4a4cb6e34d5a130455b3da3bf2";
const REV_H3_INT4: &str = "8d84e5ea06fcb341efb78478c2f5a947452f34d9";
const REV_VIGGLE_INT4: &str = "f243076c4718e2727f52c31f5774845d789235ea";
const REV_RELAY: &str = "202c35eb0a5bb64b7017d5a09ea9acea87b7a081";

const fn model(
    id: &'static str,
    display_name: &'static str,
    role: &'static str,
    subdir: &'static str,
    filename: &'static str,
    repo: &'static str,
    revision: &'static str,
    subpath: &'static str,
    size_bytes: u64,
    sha256: &'static str,
    precision: &'static str,
    min_vram_gb: u32,
    min_arch: Option<&'static str>,
    recommended: bool,
) -> MediaModel {
    MediaModel {
        id,
        display_name,
        role,
        filename,
        subdir,
        repo,
        revision,
        subpath,
        size_bytes,
        sha256,
        precision,
        min_vram_gb,
        min_arch,
        recommended,
    }
}

const MODELS: &[MediaModel] = &[
    model(
        "h3_ref2va_int8",
        "MiniMax-H3 Ref2VA · INT8",
        "dit",
        "diffusion_models",
        "minimax_h3_ref2va_pruned_int8_convrot.safetensors",
        "Comfy-Org/MiniMax-H3",
        REV_H3,
        "diffusion_models/minimax_h3_ref2va_pruned_int8_convrot.safetensors",
        20_970_379_616,
        "9255f52b6677845ad238f20dfaafa94727053694127ab7f255c048f0f9365779",
        "int8",
        16,
        None,
        true,
    ),
    model(
        "h3_fl2va_int8",
        "MiniMax-H3 FL2VA · INT8",
        "dit",
        "diffusion_models",
        "minimax_h3_fl2va_pruned_int8_convrot.safetensors",
        "Comfy-Org/MiniMax-H3",
        REV_H3,
        "diffusion_models/minimax_h3_fl2va_pruned_int8_convrot.safetensors",
        20_970_379_616,
        "e889202c41dafb67b10d67b97f0d8541508036a6090af23425a5c2615d03c47a",
        "int8",
        16,
        None,
        true,
    ),
    model(
        "h3_image_int8",
        "MiniMax-H3 Image · INT8",
        "dit",
        "diffusion_models",
        "minimax_h3_image_pruned_int8_convrot.safetensors",
        "Comfy-Org/MiniMax-H3-Image",
        REV_H3_IMAGE,
        "diffusion_models/minimax_h3_image_pruned_int8_convrot.safetensors",
        20_979_314_802,
        "83eb140f1ff95c068f8a6886e6d3f3d0d4ab2e07bb2fe6d2ef992a51146ee622",
        "int8",
        16,
        None,
        true,
    ),
    model(
        "h3_ref2va_int4",
        "MiniMax-H3 Ref2VA · INT4 低显存",
        "dit",
        "diffusion_models",
        "minimax-h3-ref2va-int4.safetensors",
        "sfumato-ai/MiniMax-H3-INT4",
        REV_H3_INT4,
        "dit/minimax-h3-ref2va-int4.safetensors",
        11_773_627_872,
        "f058e417066074ff6d523c7ccfc839a5766b7721a78629d539b4881b71acff17",
        "int4",
        12,
        None,
        true,
    ),
    model(
        "h3_fl2va_int4",
        "MiniMax-H3 FL2VA · INT4 低显存",
        "dit",
        "diffusion_models",
        "minimax-h3-fl2va-int4.safetensors",
        "sfumato-ai/MiniMax-H3-INT4",
        REV_H3_INT4,
        "dit/minimax-h3-fl2va-int4.safetensors",
        11_773_627_872,
        "6ec95525090051baf6f2611c8ded5829141aea41534d50f51641f0c3ec36646c",
        "int4",
        12,
        None,
        true,
    ),
    model(
        "viggle_swap_int4",
        "Viggle Remake Swap · INT4",
        "dit",
        "diffusion_models",
        "viggle-remake-swap-int4.safetensors",
        "sfumato-ai/Viggle-Remake-INT4",
        REV_VIGGLE_INT4,
        "dit/viggle-remake-swap-int4.safetensors",
        11_773_627_872,
        "b1a22f70f03cfa7f8f5337f7c1eba2e3d8431f0994aef27c4d0aa9eba35090de",
        "int4",
        12,
        None,
        true,
    ),
    model(
        "qwen3vl_int8",
        "Qwen3-VL 32B 文本编码器 · INT8",
        "text_encoder",
        "text_encoders",
        "qwen3vl_32b_minimax_h3_int8_convrot.safetensors",
        "Comfy-Org/MiniMax-H3",
        REV_H3,
        "text_encoders/qwen3vl_32b_minimax_h3_int8_convrot.safetensors",
        27_141_342_152,
        "bc2ced0fbea64757fa9acddccfc0b3f4819d1dcf1da6c124d690d368be283923",
        "int8",
        16,
        None,
        true,
    ),
    model(
        "qwen3vl_int4",
        "Qwen3-VL 32B 文本编码器 · INT4 低内存",
        "text_encoder",
        "text_encoders",
        "qwen3vl_32b_minimax_h3_int4.safetensors",
        "sfumato-ai/MiniMax-H3-INT4",
        REV_H3_INT4,
        "text_encoders/qwen3vl_32b_minimax_h3_int4.safetensors",
        14_725_124_160,
        "55aa13b2a012ca32f09f1c898e93f66344f3b897559068d11733dabff6ac0a6b",
        "int4",
        8,
        None,
        true,
    ),
    model(
        "video_vae_int8",
        "Video VAE · INT8",
        "vae",
        "vae",
        "minimax_h3_video_vae_int8_convrot.safetensors",
        "Comfy-Org/MiniMax-H3",
        REV_H3,
        "vae/minimax_h3_video_vae_int8_convrot.safetensors",
        2_811_065_184,
        "52a2c8c73583c86e4f41cdcce3a6ad0ea562987bc0bf3d60a0cef5f5c8e60c0e",
        "int8",
        8,
        None,
        true,
    ),
    model(
        "audio_vae_fp32",
        "Audio VAE · FP32",
        "vae",
        "vae",
        "minimax_h3_audio_vae_fp32.safetensors",
        "Comfy-Org/MiniMax-H3",
        REV_H3,
        "vae/minimax_h3_audio_vae_fp32.safetensors",
        605_254_808,
        "8e505d95dd1561d47abd43d4238fd40d9bb1ae9e147ed0a4cba778d76ae4db48",
        "fp32",
        8,
        None,
        true,
    ),
    model(
        "image_vae_fp16",
        "Image VAE · FP16",
        "vae",
        "vae",
        "minimax_h3_image_vae_fp16.safetensors",
        "Comfy-Org/MiniMax-H3-Image",
        REV_H3_IMAGE,
        "vae/minimax_h3_image_vae_fp16.safetensors",
        1_168_505_312,
        "d80e9c2e5cfc9844869961ff5a58c9a9e52182df6bfb30b26018dd7f348721af",
        "fp16",
        8,
        None,
        true,
    ),
    model(
        "relayvsr_x2",
        "RelayVSR X2 放大模型",
        "upscaler",
        "diffusion_models",
        "relayvsr_x2_lightx2v_int8_convrot.safetensors",
        "Comfy-Org/RelayVSR",
        REV_RELAY,
        "diffusion_models/relayvsr_x2_lightx2v_int8_convrot.safetensors",
        5_163_295_248,
        "240e75e0c17cf2845d559b25254a230ff7458f81449d7a8c5e7e3fb8275c7b3c",
        "int8",
        6,
        None,
        true,
    ),
    model(
        "relayvsr_vae_x2",
        "RelayVSR X2 Flash VAE",
        "vae",
        "vae",
        "relayvsr_flash_vae_x2_fp32.safetensors",
        "Comfy-Org/RelayVSR",
        REV_RELAY,
        "vae/relayvsr_flash_vae_x2_fp32.safetensors",
        127_759_464,
        "b5bb0339acb5b52545911ea29a51b4c5b805776a779222b5a14591571f42e21c",
        "fp32",
        6,
        None,
        true,
    ),
];

const BUNDLES: &[MediaBundle] = &[
    MediaBundle {
        id: "video_standard_int8",
        display_name: "视频生成 · 标准 INT8",
        description: "Ref2VA + FL2VA + Qwen3-VL INT8 + Video/Audio VAE，画质优先。",
        purpose: "video",
        model_ids: &[
            "h3_ref2va_int8",
            "h3_fl2va_int8",
            "qwen3vl_int8",
            "video_vae_int8",
            "audio_vae_fp32",
        ],
        min_vram_gb: 16,
        recommended: true,
    },
    MediaBundle {
        id: "video_low_vram_int4",
        display_name: "视频生成 · 低显存 INT4",
        description: "INT4 DiT 与 INT4 文本编码器，适合 12–16 GB 显存。",
        purpose: "video",
        model_ids: &[
            "h3_ref2va_int4",
            "h3_fl2va_int4",
            "qwen3vl_int4",
            "video_vae_int8",
            "audio_vae_fp32",
        ],
        min_vram_gb: 12,
        recommended: false,
    },
    MediaBundle {
        id: "image_standard_int8",
        display_name: "图片生成 · 标准 INT8",
        description: "MiniMax-H3 Image + Qwen3-VL INT8 + Image VAE。",
        purpose: "image",
        model_ids: &["h3_image_int8", "qwen3vl_int8", "image_vae_fp16"],
        min_vram_gb: 16,
        recommended: false,
    },
    MediaBundle {
        id: "swap_low_vram_int4",
        display_name: "角色替换 · Viggle INT4",
        description: "Viggle Remake Swap INT4 + INT4 底座与文本编码器。",
        purpose: "swap",
        model_ids: &[
            "viggle_swap_int4",
            "h3_ref2va_int4",
            "h3_fl2va_int4",
            "qwen3vl_int4",
            "video_vae_int8",
            "audio_vae_fp32",
        ],
        min_vram_gb: 12,
        recommended: false,
    },
    MediaBundle {
        id: "upscale_relayvsr",
        display_name: "AI 放大 · RelayVSR X2",
        description: "RelayVSR X2 放大模型与配套 Flash VAE。",
        purpose: "upscale",
        model_ids: &["relayvsr_x2", "relayvsr_vae_x2"],
        min_vram_gb: 6,
        recommended: false,
    },
];

pub fn models() -> &'static [MediaModel] {
    MODELS
}

pub fn bundles() -> &'static [MediaBundle] {
    BUNDLES
}

pub fn find(id: &str) -> Option<&'static MediaModel> {
    MODELS.iter().find(|m| m.id == id)
}

pub fn find_bundle(id: &str) -> Option<&'static MediaBundle> {
    BUNDLES.iter().find(|b| b.id == id)
}

pub fn model_path(models_dir: &Path, model: &MediaModel) -> PathBuf {
    models_dir.join(model.subdir).join(model.filename)
}

fn file_has_size(path: &Path, size: u64) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.len() == size)
        .unwrap_or(false)
}

fn alt_subdirs(model: &MediaModel) -> &'static [&'static str] {
    match model.role {
        "dit" => &["diffusion_models", "unet"],
        "text_encoder" => &["text_encoders", "clip"],
        "vae" => &["vae"],
        "upscaler" => &["upscaler", "upscale_models", "diffusion_models"],
        _ => &[],
    }
}

fn comfyui_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(raw) = std::env::var("COMFYUI_MODELS") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            roots.push(PathBuf::from(trimmed));
        }
    }
    if let Ok(raw) = std::env::var("COMFYUI_ROOT") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            roots.push(PathBuf::from(trimmed).join("models"));
        }
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        roots.push(PathBuf::from(home).join("ComfyUI").join("models"));
    }
    roots
}

fn hf_cache_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Ok(raw) = std::env::var("HF_HUB_CACHE") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("off") {
            roots.push(PathBuf::from(trimmed));
        }
    }
    if let Ok(raw) = std::env::var("HF_HOME") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() && !trimmed.eq_ignore_ascii_case("off") {
            roots.push(PathBuf::from(trimmed).join("hub"));
        }
    }
    if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
        roots.push(PathBuf::from(home).join(".cache").join("huggingface").join("hub"));
    }
    roots
}

fn hf_cache_match(root: &Path, model: &MediaModel) -> Option<PathBuf> {
    let snapshots = root
        .join(format!("models--{}", model.repo.replace('/', "--")))
        .join("snapshots");
    let direct = snapshots.join(model.revision).join(model.subpath);
    if file_has_size(&direct, model.size_bytes) {
        return Some(direct);
    }
    if let Ok(entries) = std::fs::read_dir(&snapshots) {
        for entry in entries.flatten() {
            let candidate = entry.path().join(model.subpath);
            if file_has_size(&candidate, model.size_bytes) {
                return Some(candidate);
            }
        }
    }
    None
}

/// Locate an installed model file. Checks the managed tela models dir first,
/// then read-only ComfyUI roots and the Hugging Face Hub cache.
pub fn locate_model(models_dir: &Path, model: &MediaModel) -> Option<PathBuf> {
    let primary = model_path(models_dir, model);
    if file_has_size(&primary, model.size_bytes) {
        return Some(primary);
    }
    let roots = comfyui_roots();
    for root in &roots {
        if let Some(found) = alt_subdirs(model)
            .iter()
            .map(|sub| root.join(sub).join(model.filename))
            .find(|p| file_has_size(p, model.size_bytes))
        {
            return Some(found);
        }
        let direct = root.join(model.subdir).join(model.filename);
        if file_has_size(&direct, model.size_bytes) {
            return Some(direct);
        }
    }
    for root in hf_cache_roots() {
        if let Some(found) = hf_cache_match(&root, model) {
            return Some(found);
        }
    }
    None
}

pub fn model_installed(models_dir: &Path, model: &MediaModel) -> bool {
    locate_model(models_dir, model).is_some()
}

pub fn checkpoint_installed(models_dir: &Path, model_id: &str) -> bool {
    let path = Path::new(model_id);
    if path.is_file() {
        return true;
    }
    if let Some(m) = MODELS
        .iter()
        .find(|m| m.id == model_id || m.filename == model_id)
    {
        if model_installed(models_dir, m) {
            return true;
        }
    }
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or(model_id);
    for root in comfyui_roots() {
        for sub in ["diffusion_models", "unet"] {
            if root.join(sub).join(name).is_file() {
                return true;
            }
        }
    }
    false
}

pub fn download_id(model_id: &str) -> String {
    format!("media:{model_id}")
}

pub fn download_urls(model: &MediaModel, hf_endpoint: &str) -> Vec<String> {
    let path = format!(
        "{}/resolve/{}/{}?download=true",
        model.repo, model.revision, model.subpath
    );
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
    bases
        .into_iter()
        .map(|base| format!("{base}/{path}"))
        .collect()
}

#[derive(Debug, Clone, Serialize)]
pub struct BundleStatus {
    pub id: &'static str,
    pub display_name: &'static str,
    pub description: &'static str,
    pub purpose: &'static str,
    pub min_vram_gb: u32,
    pub recommended: bool,
    pub model_ids: &'static [&'static str],
    pub installed_count: usize,
    pub total_count: usize,
    pub total_bytes: u64,
    pub missing_bytes: u64,
    pub ready: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct MediaModelView {
    #[serde(flatten)]
    pub model: MediaModel,
    pub installed: bool,
    pub dest_path: String,
    pub found_path: Option<String>,
    pub managed: bool,
    pub job: Option<crate::downloads::DownloadJob>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogView {
    pub engine_latest_version: &'static str,
    pub models_dir: String,
    pub bundles: Vec<BundleStatus>,
    pub models: Vec<MediaModelView>,
}

pub fn bundle_status(bundle: &MediaBundle, models_dir: &Path) -> BundleStatus {
    let mut installed_count = 0usize;
    let mut total_bytes = 0u64;
    let mut missing_bytes = 0u64;
    for id in bundle.model_ids {
        let Some(m) = find(id) else { continue };
        total_bytes += m.size_bytes;
        if model_installed(models_dir, m) {
            installed_count += 1;
        } else {
            missing_bytes += m.size_bytes;
        }
    }
    let total_count = bundle.model_ids.len();
    BundleStatus {
        id: bundle.id,
        display_name: bundle.display_name,
        description: bundle.description,
        purpose: bundle.purpose,
        min_vram_gb: bundle.min_vram_gb,
        recommended: bundle.recommended,
        model_ids: bundle.model_ids,
        installed_count,
        total_count,
        total_bytes,
        missing_bytes,
        ready: total_count > 0 && installed_count == total_count,
    }
}

pub fn catalog_view(models_dir: &Path, downloads: &DownloadManager) -> CatalogView {
    CatalogView {
        engine_latest_version: LATEST_ENGINE_VERSION,
        models_dir: models_dir.to_string_lossy().into_owned(),
        bundles: BUNDLES
            .iter()
            .map(|b| bundle_status(b, models_dir))
            .collect(),
        models: MODELS
            .iter()
            .map(|m| {
                let found = locate_model(models_dir, m);
                let managed = found
                    .as_deref()
                    .map(|p| p == model_path(models_dir, m))
                    .unwrap_or(false);
                MediaModelView {
                    model: m.clone(),
                    installed: found.is_some(),
                    dest_path: model_path(models_dir, m).to_string_lossy().into_owned(),
                    found_path: found.map(|p| p.to_string_lossy().into_owned()),
                    managed,
                    job: downloads.job(&download_id(m.id)),
                }
            })
            .collect(),
    }
}

pub fn ready_model_ids(models_dir: &Path) -> Vec<String> {
    MODELS
        .iter()
        .filter(|m| m.role == "dit" && model_installed(models_dir, m))
        .map(|m| m.filename.to_string())
        .collect()
}

pub fn models_ready(models_dir: &Path) -> bool {
    BUNDLES
        .iter()
        .any(|b| bundle_status(b, models_dir).ready)
}

pub fn recommended_bundle(_models_dir: &Path) -> &'static MediaBundle {
    &BUNDLES[0]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_ids_are_unique_and_bundles_resolve() {
        let mut ids: Vec<&str> = MODELS.iter().map(|m| m.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), MODELS.len());
        assert!(!BUNDLES.is_empty());
        for b in BUNDLES {
            assert!(!b.model_ids.is_empty());
            let mut total = 0u64;
            for id in b.model_ids {
                let m = find(id).unwrap_or_else(|| panic!("missing model {id}"));
                assert_eq!(m.repo.split('/').count(), 2);
                assert_eq!(m.sha256.len(), 64);
                assert!(m.size_bytes > 0);
                total += m.size_bytes;
            }
            assert!(total > 0);
        }
    }

    #[test]
    fn download_urls_prefer_configured_mirror_and_include_revision() {
        let m = find("relayvsr_x2").unwrap();
        let urls = download_urls(m, "https://hf-mirror.com");
        assert_eq!(
            urls[0],
            "https://hf-mirror.com/Comfy-Org/RelayVSR/resolve/202c35eb0a5bb64b7017d5a09ea9acea87b7a081/diffusion_models/relayvsr_x2_lightx2v_int8_convrot.safetensors?download=true"
        );
        assert!(urls.iter().any(|u| u.starts_with("https://huggingface.co/")));
    }

    #[test]
    fn bundle_readiness_requires_every_file() {
        let dir = std::env::temp_dir().join(format!("finestar-media-catalog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bundle = find_bundle("upscale_relayvsr").unwrap();
        assert!(!bundle_status(bundle, &dir).ready);
        std::fs::create_dir_all(dir.join("diffusion_models")).unwrap();
        std::fs::create_dir_all(dir.join("vae")).unwrap();
        for id in bundle.model_ids {
            let m = find(id).unwrap();
            let path = model_path(&dir, m);
            let f = std::fs::File::create(&path).unwrap();
            f.set_len(m.size_bytes.min(4)).unwrap();
        }
        // Sparse files with a short length do not match expected size.
        assert!(!bundle_status(bundle, &dir).ready);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
