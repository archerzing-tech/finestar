//! Real hardware / engine resource sampling for the overview sensors card.
//!
//! The desktop UI shows GPU utilisation, GPU memory, slot occupancy and context
//! usage. Slot occupancy stays in `LiveMetrics` (polled every second); this
//! module supplies the slower 5 s samples: GPU state via `nvidia-smi` and
//! context usage from the engine's `/slots` (falling back to `/props` and
//! `/health` for the configured maximum context).

use crate::process::{decode_output, tokio_no_window};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub struct GpuSample {
    pub utilization_pct: f64,
    pub memory_used_mb: f64,
    pub memory_total_mb: f64,
}

/// Parse one `nvidia-smi --query-gpu=utilization.gpu,memory.used,memory.total --format=csv,noheader,nounits`
/// line, e.g. `1, 10777, 12288`.
pub fn parse_nvidia_smi(output: &str) -> Option<GpuSample> {
    let line = output.lines().map(str::trim).find(|l| !l.is_empty())?;
    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    if parts.len() < 3 {
        return None;
    }
    let utilization_pct = parts[0].parse::<f64>().ok()?;
    let memory_used_mb = parts[1].parse::<f64>().ok()?;
    let memory_total_mb = parts[2].parse::<f64>().ok()?;
    if memory_total_mb <= 0.0 {
        return None;
    }
    Some(GpuSample {
        utilization_pct,
        memory_used_mb,
        memory_total_mb,
    })
}

/// Query the first NVIDIA GPU for utilisation and memory. Returns `None` when
/// `nvidia-smi` is missing, fails or times out (e.g. no NVIDIA GPU).
pub async fn fetch_gpu_sample() -> Option<GpuSample> {
    let mut cmd = tokio::process::Command::new("nvidia-smi");
    cmd.args([
        "--query-gpu=utilization.gpu,memory.used,memory.total",
        "--format=csv,noheader,nounits",
    ])
    .stdin(std::process::Stdio::null())
    .kill_on_drop(true);
    tokio_no_window(&mut cmd);
    let output = tokio::time::timeout(Duration::from_secs(2), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_nvidia_smi(&decode_output(&output.stdout))
}

/// Parse the `/slots` payload into `(context_tokens, context_max)`.
/// `context_tokens` is the largest `n_prompt_tokens` currently held by a slot,
/// `context_max` is the slot's `n_ctx`.
pub fn parse_slots_context(value: &Value) -> (Option<u32>, Option<u32>) {
    let items: Vec<&Value> = match value {
        Value::Array(items) => items.iter().collect(),
        Value::Object(_) => vec![value],
        _ => return (None, None),
    };
    let mut tokens: Option<u32> = None;
    let mut max: Option<u32> = None;
    for item in items {
        if !item.is_object() {
            continue;
        }
        if let Some(n) = item.get("n_prompt_tokens").and_then(Value::as_u64) {
            let n = n as u32;
            tokens = Some(tokens.map_or(n, |cur| cur.max(n)));
        }
        if let Some(n) = item.get("n_ctx").and_then(Value::as_u64) {
            let n = n as u32;
            max = Some(max.map_or(n, |cur| cur.max(n)));
        }
    }
    (tokens, max)
}

async fn get_json(
    client: &reqwest::Client,
    url: &str,
    internal_key: Option<&str>,
) -> Option<Value> {
    let mut req = client.get(url).timeout(Duration::from_secs(2));
    if let Some(key) = internal_key.filter(|k| !k.trim().is_empty()) {
        req = req.header(reqwest::header::AUTHORIZATION, format!("Bearer {}", key.trim()));
    }
    let resp = req.send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.bytes().await.ok()?;
    serde_json::from_slice(&body).ok()
}

/// Read `(context_tokens, context_max)` from the upstream engine.
pub async fn fetch_engine_context(
    client: &reqwest::Client,
    base: &str,
    internal_key: Option<&str>,
) -> (Option<u32>, Option<u32>) {
    let base = base.trim_end_matches('/');
    let mut tokens = None;
    let mut max = None;
    if let Some(slots) = get_json(client, &format!("{base}/slots"), internal_key).await {
        let (t, m) = parse_slots_context(&slots);
        tokens = t;
        max = m;
    }
    if max.is_none() {
        if let Some(props) = get_json(client, &format!("{base}/props"), internal_key).await {
            max = props
                .pointer("/default_generation_settings/n_ctx")
                .and_then(Value::as_u64)
                .map(|n| n as u32);
        }
    }
    if max.is_none() {
        if let Some(health) = get_json(client, &format!("{base}/health"), internal_key).await {
            max = health
                .get("max_context")
                .and_then(Value::as_u64)
                .map(|n| n as u32);
        }
    }
    (tokens, max)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_smi_line() {
        let sample = parse_nvidia_smi("1, 10777, 12288\n").unwrap();
        assert_eq!(sample.utilization_pct, 1.0);
        assert_eq!(sample.memory_used_mb, 10777.0);
        assert_eq!(sample.memory_total_mb, 12288.0);
        assert!(parse_nvidia_smi("").is_none());
        assert!(parse_nvidia_smi("[N/A], 1, 2").is_none());
        assert!(parse_nvidia_smi("3, 4, 0").is_none());
    }

    #[test]
    fn parses_slots_context() {
        let slots = serde_json::json!([
            { "id": 0, "n_ctx": 131072, "is_processing": false, "n_prompt_tokens": 1662 }
        ]);
        assert_eq!(parse_slots_context(&slots), (Some(1662), Some(131072)));
        let multi = serde_json::json!([
            { "n_ctx": 4096, "n_prompt_tokens": 100 },
            { "n_ctx": 4096, "n_prompt_tokens": 250 }
        ]);
        assert_eq!(parse_slots_context(&multi), (Some(250), Some(4096)));
        assert_eq!(parse_slots_context(&serde_json::json!([])), (None, None));
        assert_eq!(parse_slots_context(&serde_json::json!("nope")), (None, None));
    }
}
