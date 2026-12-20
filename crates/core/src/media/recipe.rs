use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Video,
    Image,
    Swap,
    Upscale,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Video => "video",
            MediaKind::Image => "image",
            MediaKind::Swap => "swap",
            MediaKind::Upscale => "upscale",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RefRole {
    Image,
    Video,
    Audio,
    FirstFrame,
    LastFrame,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaRef {
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub asset_id: Option<String>,
    pub role: RefRole,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioMode {
    None,
    Generate,
    Forced,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct QuantSpec {
    #[serde(default)]
    pub dit: Option<String>,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub video_vae_dec: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LoraRef {
    pub path: String,
    #[serde(default)]
    pub strength: Option<f32>,
    #[serde(default)]
    pub fold: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct UpscaleSpec {
    pub model: String,
    #[serde(default)]
    pub scale: Option<f32>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct OutputSpec {
    #[serde(default)]
    pub crf: Option<u32>,
    #[serde(default)]
    pub metadata: Option<String>,
    #[serde(default)]
    pub format: Option<String>,
}

fn schema_default() -> u32 {
    1
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaRecipe {
    #[serde(default = "schema_default")]
    pub schema: u32,
    pub kind: MediaKind,
    #[serde(default)]
    pub prompt: String,
    #[serde(default)]
    pub model_id: String,
    #[serde(default)]
    pub refs: Vec<MediaRef>,
    #[serde(default)]
    pub steps: Option<u32>,
    #[serde(default)]
    pub cfg: Option<f32>,
    #[serde(default)]
    pub sampler: Option<String>,
    #[serde(default)]
    pub shift: Option<String>,
    #[serde(default)]
    pub preset: Option<String>,
    #[serde(default)]
    pub knots: Vec<f32>,
    #[serde(default)]
    pub loras: Vec<LoraRef>,
    #[serde(default)]
    pub seed: Option<i64>,
    #[serde(default)]
    pub vram_budget_gb: Option<u32>,
    #[serde(default)]
    pub quant: QuantSpec,
    #[serde(default)]
    pub size: Option<String>,
    #[serde(default)]
    pub frames: Option<u32>,
    #[serde(default)]
    pub duration_secs: Option<f32>,
    #[serde(default)]
    pub audio: Option<AudioMode>,
    #[serde(default)]
    pub upscale: Option<UpscaleSpec>,
    #[serde(default)]
    pub output: OutputSpec,
}

#[derive(Clone, Debug, Serialize)]
pub struct RecipeIssue {
    pub level: &'static str,
    pub code: String,
    pub field: Option<String>,
    pub message: String,
}

impl RecipeIssue {
    pub fn error(code: &str, field: Option<&str>, message: impl Into<String>) -> Self {
        Self {
            level: "error",
            code: code.into(),
            field: field.map(String::from),
            message: message.into(),
        }
    }
}

fn valid_size(size: &str) -> bool {
    let Some((w, h)) = size.split_once('x').or_else(|| size.split_once('X')) else {
        return false;
    };
    let (Ok(w), Ok(h)) = (w.parse::<u32>(), h.parse::<u32>()) else {
        return false;
    };
    w >= 64 && h >= 64 && w <= 8192 && h <= 8192 && w % 2 == 0 && h % 2 == 0
}

pub fn snap_frames(seconds: f32) -> u32 {
    let n = (seconds.max(0.5) * 24.0).round();
    let k = ((n - 5.0) / 17.0).round().max(0.0);
    17 * k as u32 + 5
}

pub fn validate(recipe: &MediaRecipe) -> Vec<RecipeIssue> {
    let mut issues = Vec::new();
    if recipe.schema != 1 {
        issues.push(RecipeIssue::error(
            "unsupported_schema",
            Some("schema"),
            format!("不支持的配方版本：{}", recipe.schema),
        ));
    }
    if let Some(size) = &recipe.size {
        if !valid_size(size) {
            issues.push(RecipeIssue::error(
                "invalid_size",
                Some("size"),
                "分辨率格式应为 宽x高（偶数，64–8192），例如 736x1312",
            ));
        }
    }
    for (i, r) in recipe.refs.iter().enumerate() {
        if r.path.as_deref().unwrap_or("").trim().is_empty()
            && r.asset_id.as_deref().unwrap_or("").trim().is_empty()
        {
            issues.push(RecipeIssue::error(
                "invalid_ref",
                Some("refs"),
                format!("第 {} 个引用缺少文件或素材 ID", i + 1),
            ));
        }
    }
    if let Some(frames) = recipe.frames {
        if frames == 0 || frames > 2000 {
            issues.push(RecipeIssue::error(
                "invalid_frames",
                Some("frames"),
                "帧数必须在 1–2000 之间",
            ));
        }
    }
    if let Some(d) = recipe.duration_secs {
        if !(0.1..=120.0).contains(&d) {
            issues.push(RecipeIssue::error(
                "invalid_duration",
                Some("duration_secs"),
                "时长必须在 0.1–120 秒之间",
            ));
        }
    }
    match recipe.kind {
        MediaKind::Upscale => {
            let source_refs = recipe
                .refs
                .iter()
                .filter(|r| matches!(r.role, RefRole::Image | RefRole::Video))
                .count();
            if source_refs != 1 {
                issues.push(RecipeIssue::error(
                    "invalid_ref",
                    Some("refs"),
                    "放大模式需要且只能有 1 个图片或视频引用",
                ));
            }
            if recipe.upscale.as_ref().map(|u| u.model.trim().is_empty()).unwrap_or(true) {
                issues.push(RecipeIssue::error(
                    "model_missing",
                    Some("upscale"),
                    "放大模式需要指定放大器模型（如 relayvsr）",
                ));
            }
        }
        MediaKind::Image => {
            if recipe.prompt.trim().is_empty() {
                issues.push(RecipeIssue::error(
                    "prompt_empty",
                    Some("prompt"),
                    "请填写提示词",
                ));
            }
            if recipe.model_id.trim().is_empty() {
                issues.push(RecipeIssue::error(
                    "model_missing",
                    Some("model_id"),
                    "请选择模型",
                ));
            }
        }
        MediaKind::Video | MediaKind::Swap => {
            if recipe.prompt.trim().is_empty() {
                issues.push(RecipeIssue::error(
                    "prompt_empty",
                    Some("prompt"),
                    "请填写提示词",
                ));
            }
            if recipe.model_id.trim().is_empty() {
                issues.push(RecipeIssue::error(
                    "model_missing",
                    Some("model_id"),
                    "请选择模型",
                ));
            }
            if matches!(recipe.kind, MediaKind::Swap) && recipe.refs.is_empty() {
                issues.push(RecipeIssue::error(
                    "invalid_ref",
                    Some("refs"),
                    "角色替换需要至少 1 个参考素材或引导视频",
                ));
            }
        }
    }
    for lora in &recipe.loras {
        if lora.path.trim().is_empty() {
            issues.push(RecipeIssue::error(
                "invalid_lora",
                Some("loras"),
                "LoRA 路径不能为空",
            ));
        }
    }
    issues
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base(kind: MediaKind) -> MediaRecipe {
        MediaRecipe {
            schema: 1,
            kind,
            prompt: "a cat".into(),
            model_id: "model.safetensors".into(),
            refs: vec![],
            steps: None,
            cfg: None,
            sampler: None,
            shift: None,
            preset: None,
            knots: vec![],
            loras: vec![],
            seed: None,
            vram_budget_gb: None,
            quant: QuantSpec::default(),
            size: None,
            frames: None,
            duration_secs: None,
            audio: None,
            upscale: None,
            output: OutputSpec::default(),
        }
    }

    #[test]
    fn validates_basic_recipes() {
        assert!(validate(&base(MediaKind::Video)).is_empty());
        let mut r = base(MediaKind::Video);
        r.prompt = "  ".into();
        assert_eq!(validate(&r)[0].code, "prompt_empty");
        let mut r = base(MediaKind::Video);
        r.model_id = "".into();
        assert_eq!(validate(&r)[0].code, "model_missing");
        let mut r = base(MediaKind::Video);
        r.size = Some("736x1313".into());
        assert_eq!(validate(&r)[0].code, "invalid_size");
    }

    #[test]
    fn upscale_requires_one_source_and_model() {
        let mut r = base(MediaKind::Upscale);
        r.prompt = "".into();
        let issues = validate(&r);
        assert!(issues.iter().any(|i| i.code == "invalid_ref"));
        assert!(issues.iter().any(|i| i.code == "model_missing"));
        r.refs.push(MediaRef {
            path: Some("in.mp4".into()),
            asset_id: None,
            role: RefRole::Video,
        });
        r.upscale = Some(UpscaleSpec {
            model: "relayvsr".into(),
            scale: Some(2.0),
        });
        assert!(validate(&r).is_empty());
    }

    #[test]
    fn snaps_duration_to_frame_rule() {
        assert_eq!(snap_frames(1.0), 22);
        assert_eq!(snap_frames(2.0), 56);
        for n in [5u32, 22, 39, 56, 73, 124] {
            assert_eq!(n % 17, 5);
        }
        let snapped = snap_frames(3.0);
        assert_eq!(snapped % 17, 5);
    }
}
