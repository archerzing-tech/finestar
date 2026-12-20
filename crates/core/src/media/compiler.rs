use super::recipe::{snap_frames, AudioMode, MediaKind, MediaRecipe, RecipeIssue, RefRole};
use std::path::Path;

#[derive(Clone, Debug)]
pub struct CompileCtx<'a> {
    /// Prompt text; long prompts are written to a temp file by the queue and passed as `@file`.
    pub prompt_arg: &'a str,
    pub output_path: &'a str,
    /// Resolved source path for `upscale` (first image/video ref).
    pub source_path: Option<&'a str>,
    /// Absolute path overrides for refs, keyed by ref index. Empty means use `ref.path`.
    pub resolved_refs: &'a [Option<String>],
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct CompiledJob {
    pub argv: Vec<String>,
    pub output_ext: String,
    pub expects_video: bool,
}

pub fn output_ext(recipe: &MediaRecipe, source_path: Option<&str>) -> String {
    match recipe.kind {
        MediaKind::Video | MediaKind::Swap => "mp4".into(),
        MediaKind::Image => match recipe.output.format.as_deref() {
            Some("jpg") | Some("jpeg") => "jpg".into(),
            _ => "png".into(),
        },
        MediaKind::Upscale => {
            if let Some(src) = source_path {
                if let Some(ext) = Path::new(src).extension().and_then(|e| e.to_str()) {
                    return ext.to_ascii_lowercase();
                }
            }
            "mp4".into()
        }
    }
}

pub fn compile(recipe: &MediaRecipe, ctx: &CompileCtx) -> Result<CompiledJob, Vec<RecipeIssue>> {
    let mut issues = super::recipe::validate(recipe);
    if issues.iter().any(|i| i.level == "error") {
        return Err(issues);
    }
    let expects_video = match recipe.kind {
        MediaKind::Video | MediaKind::Swap => true,
        MediaKind::Image => false,
        MediaKind::Upscale => Path::new(ctx.source_path.unwrap_or("")).extension()
            .and_then(|e| e.to_str())
            .map(|e| matches!(e.to_ascii_lowercase().as_str(), "mp4" | "mov" | "webm" | "mkv"))
            .unwrap_or(true),
    };
    let ext = output_ext(recipe, ctx.source_path);
    let mut argv: Vec<String> = vec!["render".into()];

    if recipe.kind == MediaKind::Upscale {
        let Some(src) = ctx.source_path else {
            issues.push(RecipeIssue::error(
                "invalid_ref",
                Some("refs"),
                "无法解析放大源文件",
            ));
            return Err(issues);
        };
        let spec = recipe.upscale.as_ref().expect("validated");
        let mut upscaler = spec.model.trim().to_string();
        if let Some(scale) = spec.scale {
            if (scale - 2.0).abs() > f32::EPSILON {
                upscaler = format!("{upscaler}:x{}", trim_float(scale));
            }
        }
        argv.extend([
            "-i".into(),
            src.to_string(),
            "--upscaler".into(),
            upscaler,
            "-o".into(),
            ctx.output_path.to_string(),
        ]);
        return Ok(CompiledJob {
            argv,
            output_ext: ext,
            expects_video,
        });
    }

    argv.push("--checkpoint".into());
    argv.push(recipe.model_id.trim().to_string());

    for (key, value) in [
        ("dit", recipe.quant.dit.as_deref()),
        ("text", recipe.quant.text.as_deref()),
        ("vae-video-dec", recipe.quant.video_vae_dec.as_deref()),
    ] {
        if let Some(v) = value.map(str::trim).filter(|v| !v.is_empty()) {
            argv.extend(["--quant".into(), format!("{key}={v}")]);
        }
    }

    for lora in &recipe.loras {
        let strength = lora.strength.unwrap_or(1.0);
        let mut spec = format!("{}:{}", lora.path.trim(), trim_float(strength));
        if lora.fold {
            spec.push_str(":fold");
        }
        argv.extend(["--lora".into(), spec]);
    }

    for (i, r) in recipe.refs.iter().enumerate() {
        let resolved = ctx
            .resolved_refs
            .get(i)
            .and_then(|v| v.clone())
            .or_else(|| r.path.clone());
        let Some(path) = resolved.filter(|p| !p.trim().is_empty()) else {
            issues.push(RecipeIssue::error(
                "invalid_ref",
                Some("refs"),
                format!("第 {} 个引用没有可用的文件路径", i + 1),
            ));
            continue;
        };
        let flag = match r.role {
            RefRole::Image | RefRole::Video | RefRole::Audio => "--ref",
            RefRole::FirstFrame => "--first-frame",
            RefRole::LastFrame => "--last-frame",
        };
        argv.extend([flag.into(), path]);
    }
    if !issues.is_empty() {
        return Err(issues);
    }

    if let Some(preset) = recipe.preset.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        argv.extend(["--preset".into(), preset.into()]);
    }
    if let Some(sampler) = recipe.sampler.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        argv.extend(["--sampler".into(), sampler.into()]);
    }
    if let Some(steps) = recipe.steps {
        argv.extend(["--steps".into(), steps.to_string()]);
    }
    if let Some(cfg) = recipe.cfg {
        argv.extend(["--cfg".into(), trim_float(cfg)]);
    }
    if let Some(shift) = recipe.shift.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        argv.extend(["--shift".into(), shift.into()]);
    }
    if !recipe.knots.is_empty() {
        let knots = recipe
            .knots
            .iter()
            .map(|k| trim_float(*k))
            .collect::<Vec<_>>()
            .join(",");
        argv.extend(["--knots".into(), knots]);
    }
    if let Some(size) = recipe.size.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        argv.extend(["--size".into(), size.into()]);
    }
    let frames = recipe.frames.or_else(|| recipe.duration_secs.map(snap_frames));
    if let Some(frames) = frames {
        if recipe.kind != MediaKind::Image {
            argv.extend(["--frames".into(), frames.to_string()]);
        }
    }
    if let Some(audio) = recipe.audio {
        let mode = match audio {
            AudioMode::None => "none",
            AudioMode::Generate => "generate",
            AudioMode::Forced => "forced",
        };
        argv.extend(["--audio".into(), mode.into()]);
    }
    if let Some(seed) = recipe.seed {
        argv.extend(["--seed".into(), seed.to_string()]);
    }
    if let Some(budget) = recipe.vram_budget_gb {
        argv.extend(["--vram-budget".into(), format!("{budget}gb")]);
    }
    if let Some(crf) = recipe.output.crf {
        argv.extend(["--crf".into(), crf.to_string()]);
    }
    if let Some(meta) = recipe.output.metadata.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        argv.extend(["--metadata".into(), meta.into()]);
    }
    if recipe.kind == MediaKind::Image {
        argv.extend(["--frames".into(), "1".into()]);
    }

    argv.extend(["--prompt".into(), ctx.prompt_arg.to_string()]);
    argv.extend(["-o".into(), ctx.output_path.to_string()]);
    Ok(CompiledJob {
        argv,
        output_ext: ext,
        expects_video,
    })
}

fn trim_float(v: f32) -> String {
    let s = format!("{v:.4}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s.is_empty() { "0".into() } else { s.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::media::recipe::*;

    fn video_recipe() -> MediaRecipe {
        MediaRecipe {
            schema: 1,
            kind: MediaKind::Video,
            prompt: "replace <Picture 1>".into(),
            model_id: "minimax_h3_ref2va_pruned_int8_convrot.safetensors".into(),
            refs: vec![MediaRef {
                path: Some("/models/face.png".into()),
                asset_id: None,
                role: RefRole::Image,
            }],
            steps: Some(6),
            cfg: Some(1.0),
            sampler: Some("euler".into()),
            shift: None,
            preset: None,
            knots: vec![],
            loras: vec![LoraRef {
                path: "pika_h3.safetensors".into(),
                strength: Some(1.0),
                fold: true,
            }],
            seed: Some(42),
            vram_budget_gb: Some(12),
            quant: QuantSpec {
                dit: Some("int8".into()),
                text: Some("int8".into()),
                video_vae_dec: Some("int8".into()),
            },
            size: Some("736x1312".into()),
            frames: Some(73),
            duration_secs: None,
            audio: Some(AudioMode::Generate),
            upscale: None,
            output: OutputSpec::default(),
        }
    }

    fn ctx<'a>() -> CompileCtx<'a> {
        CompileCtx {
            prompt_arg: "replace <Picture 1>",
            output_path: "/tmp/job1.mp4",
            source_path: None,
            resolved_refs: &[],
        }
    }

    #[test]
    fn compiles_video_argv() {
        let job = compile(&video_recipe(), &ctx()).unwrap();
        assert_eq!(job.output_ext, "mp4");
        assert!(job.expects_video);
        let argv = job.argv.join(" ");
        assert!(argv.starts_with("render --checkpoint minimax_h3_ref2va_pruned_int8_convrot.safetensors"));
        assert!(argv.contains("--quant dit=int8 --quant text=int8 --quant vae-video-dec=int8"));
        assert!(argv.contains("--lora pika_h3.safetensors:1:fold"));
        assert!(argv.contains("--ref /models/face.png"));
        assert!(argv.contains("--sampler euler --steps 6 --cfg 1"));
        assert!(argv.contains("--size 736x1312 --frames 73 --audio generate --seed 42 --vram-budget 12gb"));
        assert!(argv.ends_with("--prompt replace <Picture 1> -o /tmp/job1.mp4"));
    }

    #[test]
    fn compiles_upscale_without_checkpoint() {
        let mut r = video_recipe();
        r.kind = MediaKind::Upscale;
        r.prompt = "".into();
        r.model_id = "".into();
        r.upscale = Some(UpscaleSpec {
            model: "relayvsr".into(),
            scale: Some(2.0),
        });
        r.refs = vec![MediaRef {
            path: Some("/tmp/clip.mp4".into()),
            asset_id: None,
            role: RefRole::Video,
        }];
        let c = CompileCtx {
            prompt_arg: "",
            output_path: "/tmp/out.mp4",
            source_path: Some("/tmp/clip.mp4"),
            resolved_refs: &[],
        };
        let job = compile(&r, &c).unwrap();
        assert_eq!(job.argv, vec!["render", "-i", "/tmp/clip.mp4", "--upscaler", "relayvsr", "-o", "/tmp/out.mp4"]);
        assert!(job.expects_video);
    }

    #[test]
    fn rejects_invalid_recipe_without_argv() {
        let mut r = video_recipe();
        r.model_id = "".into();
        let err = compile(&r, &ctx()).unwrap_err();
        assert!(err.iter().any(|i| i.code == "model_missing"));
    }

    #[test]
    fn duration_becomes_frames() {
        let mut r = video_recipe();
        r.frames = None;
        r.duration_secs = Some(2.0);
        let job = compile(&r, &ctx()).unwrap();
        let argv = job.argv.join(" ");
        assert!(argv.contains("--frames 56"));
    }
}
