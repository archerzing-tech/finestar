//! Download acceleration helpers.
//!
//! Two independent knobs:
//!
//! - `github_mirror`: how GitHub downloads (Strata installer, release metadata)
//!   are accelerated. `"ghspeed"` (default) follows the local [GHSpeed] tool:
//!   it reads the measured mirror pool from `~/.ghspeed/dyn.json` and falls back
//!   to the direct URL. A concrete URL prefix (e.g. `https://gh-proxy.com`) fixes
//!   one mirror, `"direct"` disables mirrors.
//! - `hf_endpoint`: the `HF_ENDPOINT` exposed to child processes such as Strata so
//!   Hugging Face downloads can go through `https://hf-mirror.com`.
//!
//! [GHSpeed]: https://github.com/archerzing-tech/ghspeed

use serde::Serialize;
use std::path::{Path, PathBuf};

/// Common GitHub proxy prefixes shown as presets in the UI. GHSpeed's own
/// measured pool (when installed) takes precedence in auto mode.
pub const GITHUB_MIRROR_PRESETS: &[&str] = &["https://gh-proxy.com", "https://cors.isteed.cc"];

/// Common Hugging Face endpoints shown as presets in the UI.
pub const HF_ENDPOINT_PRESETS: &[&str] = &["https://hf-mirror.com", "https://huggingface.co"];

/// Hugging Face endpoint used when the user has not chosen one.
pub const DEFAULT_HF_ENDPOINT: &str = "https://hf-mirror.com";

/// `github_mirror` value meaning "follow the local GHSpeed mirror pool".
pub const GITHUB_MIRROR_AUTO: &str = "ghspeed";

/// `github_mirror` value meaning "always connect directly".
pub const GITHUB_MIRROR_DIRECT: &str = "direct";

fn normalize_prefix(value: &str) -> String {
    value.trim().trim_end_matches('/').to_string()
}

fn is_github_url(url: &str) -> bool {
    url.starts_with("https://github.com/")
        || url.starts_with("https://api.github.com/")
        || url.starts_with("https://raw.githubusercontent.com/")
        || url.starts_with("https://objects.githubusercontent.com/")
}

fn dedupe_push(out: &mut Vec<String>, value: String) {
    if !value.is_empty() && !out.iter().any(|v| v == &value) {
        out.push(value);
    }
}

/// Rewrite a GitHub URL through a mirror prefix. Non-GitHub URLs, `"direct"`,
/// and an empty mirror are returned unchanged.
pub fn github_url(url: &str, mirror: &str) -> String {
    let mirror = normalize_prefix(mirror);
    if mirror.is_empty() || mirror == GITHUB_MIRROR_DIRECT || mirror == GITHUB_MIRROR_AUTO || !is_github_url(url) {
        return url.to_string();
    }
    format!("{mirror}/{url}")
}

/// Whether a configured HF endpoint should be passed to children as
/// `HF_ENDPOINT`. Empty and the official default are treated as "do nothing"
/// because Hugging Face tooling already defaults to the official host.
pub fn effective_hf_endpoint(endpoint: &str) -> Option<String> {
    let endpoint = normalize_prefix(endpoint);
    if endpoint.is_empty() || endpoint == "https://huggingface.co" || endpoint == "http://huggingface.co" {
        return None;
    }
    Some(endpoint)
}

fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()))
        .map(PathBuf::from)
}

/// GHSpeed data directory (`dyn.json`, `state.json`, `activity.log`).
pub fn ghspeed_data_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("GHSPEED_DATA_DIR") {
        let p = PathBuf::from(dir.trim());
        if !p.as_os_str().is_empty() {
            return Some(p);
        }
    }
    let dir = home_dir()?.join(".ghspeed");
    if dir.is_dir() {
        Some(dir)
    } else {
        None
    }
}

/// Locate the local GHSpeed CLI (`ghspeed-cli.exe` on Windows, `ghspeed` elsewhere).
pub fn find_ghspeed_cli() -> Option<PathBuf> {
    if let Ok(bin) = std::env::var("GHSPEED_CLI") {
        let p = PathBuf::from(bin.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let exe_names: &[&str] = if cfg!(target_os = "windows") {
        &["ghspeed-cli.exe", "ghspeed.exe"]
    } else {
        &["ghspeed-cli", "ghspeed"]
    };
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(paths) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&paths) {
            for name in exe_names {
                candidates.push(dir.join(name));
            }
        }
    }
    if cfg!(target_os = "windows") {
        for base in ["LOCALAPPDATA", "ProgramFiles", "ProgramFiles(x86)"] {
            if let Ok(dir) = std::env::var(base) {
                let base = PathBuf::from(dir);
                for sub in ["Programs/GHSpeed", "GHSpeed"] {
                    candidates.push(base.join(sub).join("ghspeed-cli.exe"));
                }
            }
        }
    } else if let Some(home) = home_dir() {
        candidates.push(home.join(".local/bin/ghspeed"));
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// Read the measured mirror pool GHSpeed stores in `dyn.json`.
pub fn ghspeed_mirrors_from(data_dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(text) = std::fs::read_to_string(data_dir.join("dyn.json")) else {
        return out;
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return out;
    };
    if let Some(entries) = value.get("mirrors").and_then(|v| v.as_array()) {
        for entry in entries {
            let raw = match entry {
                serde_json::Value::String(s) => Some(s.as_str()),
                serde_json::Value::Array(parts) => parts.first().and_then(|v| v.as_str()),
                _ => None,
            };
            if let Some(raw) = raw {
                let url = normalize_prefix(raw);
                if url.starts_with("http://") || url.starts_with("https://") {
                    dedupe_push(&mut out, url);
                }
            }
        }
    }
    out
}

fn env_mirrors() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(raw) = std::env::var("GHSPEED_MIRRORS") {
        for part in raw.split(',') {
            let url = normalize_prefix(part);
            if url.starts_with("http://") || url.starts_with("https://") {
                dedupe_push(&mut out, url);
            }
        }
    }
    out
}

fn hosts_pinned() -> bool {
    let hosts = if cfg!(target_os = "windows") {
        std::env::var("SystemRoot")
            .map(|root| PathBuf::from(root).join("System32/drivers/etc/hosts"))
            .unwrap_or_else(|_| PathBuf::from("C:/Windows/System32/drivers/etc/hosts"))
    } else {
        PathBuf::from("/etc/hosts")
    };
    std::fs::read_to_string(hosts)
        .map(|text| text.to_ascii_lowercase().contains("ghspeed"))
        .unwrap_or(false)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct GHSpeedInfo {
    pub installed: bool,
    pub cli: Option<String>,
    pub data_dir: Option<String>,
    /// Measured mirror prefixes from GHSpeed (dyn.json + GHSPEED_MIRRORS), in order.
    pub mirrors: Vec<String>,
    pub hosts_pinned: bool,
}

/// Detect the local GHSpeed installation and its measured mirror pool.
pub fn ghspeed_info() -> GHSpeedInfo {
    let cli = find_ghspeed_cli();
    let data_dir = ghspeed_data_dir();
    let mut mirrors = data_dir.as_deref().map(ghspeed_mirrors_from).unwrap_or_default();
    for m in env_mirrors() {
        dedupe_push(&mut mirrors, m);
    }
    let installed = cli.is_some() || data_dir.is_some();
    GHSpeedInfo {
        installed,
        cli: cli.map(|p| p.to_string_lossy().into_owned()),
        data_dir: data_dir.map(|p| p.to_string_lossy().into_owned()),
        mirrors,
        hosts_pinned: hosts_pinned(),
    }
}

/// Mirror prefixes to try for a configured `github_mirror` value.
pub fn github_mirror_prefixes(configured: &str) -> Vec<String> {
    let value = configured.trim();
    if value == GITHUB_MIRROR_DIRECT {
        return Vec::new();
    }
    if !value.is_empty() && value != GITHUB_MIRROR_AUTO && !value.eq_ignore_ascii_case("auto") {
        return vec![normalize_prefix(value)];
    }
    let info = ghspeed_info();
    if info.installed && !info.mirrors.is_empty() {
        info.mirrors
    } else {
        Vec::new()
    }
}

/// Ordered download URLs for a GitHub URL: GHSpeed/mirror candidates first
/// (based on the configured mode), direct URL last as fallback. Non-GitHub
/// URLs are returned untouched.
pub fn github_url_candidates(url: &str, configured: &str) -> Vec<String> {
    if !is_github_url(url) {
        return vec![url.to_string()];
    }
    let mut out = Vec::new();
    for prefix in github_mirror_prefixes(configured) {
        dedupe_push(&mut out, format!("{prefix}/{url}"));
    }
    dedupe_push(&mut out, url.to_string());
    out
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct AccelPresets {
    pub github_mirror_presets: Vec<String>,
    pub hf_endpoint_presets: Vec<String>,
    pub default_hf_endpoint: String,
    pub ghspeed: GHSpeedInfo,
}

pub fn presets() -> AccelPresets {
    AccelPresets {
        github_mirror_presets: GITHUB_MIRROR_PRESETS.iter().map(|s| (*s).to_string()).collect(),
        hf_endpoint_presets: HF_ENDPOINT_PRESETS.iter().map(|s| (*s).to_string()).collect(),
        default_hf_endpoint: DEFAULT_HF_ENDPOINT.to_string(),
        ghspeed: ghspeed_info(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("finestar-accel-{}-{}", tag, std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn github_url_rewrites_only_github_hosts() {
        assert_eq!(
            github_url("https://github.com/Niko1221/Strata/releases/latest/download/install.sh", "https://gh-proxy.com/"),
            "https://gh-proxy.com/https://github.com/Niko1221/Strata/releases/latest/download/install.sh"
        );
        assert_eq!(
            github_url("https://raw.githubusercontent.com/a/b/main/c.ps1", "https://gh-proxy.com"),
            "https://gh-proxy.com/https://raw.githubusercontent.com/a/b/main/c.ps1"
        );
        assert_eq!(github_url("https://github.com/a/b", ""), "https://github.com/a/b");
        assert_eq!(github_url("https://github.com/a/b", "direct"), "https://github.com/a/b");
        assert_eq!(
            github_url("https://pkgs.tailscale.com/stable/?mode=json", "https://gh-proxy.com"),
            "https://pkgs.tailscale.com/stable/?mode=json"
        );
    }

    #[test]
    fn hf_endpoint_skips_official_default() {
        assert_eq!(effective_hf_endpoint("https://hf-mirror.com/"), Some("https://hf-mirror.com".into()));
        assert_eq!(effective_hf_endpoint("https://huggingface.co"), None);
        assert_eq!(effective_hf_endpoint(""), None);
    }

    #[test]
    fn reads_ghspeed_dynamic_mirror_pool() {
        let dir = temp("ghspeed");
        std::fs::write(
            dir.join("dyn.json"),
            br#"{"mirrors":[["https://gh-proxy.com/",2.4,0.0],["https://mirror.example.com",3.0,0.0],["ftp://bad",1,1]],"mirror_stats":{}}"#,
        )
        .unwrap();
        let mirrors = ghspeed_mirrors_from(&dir);
        assert_eq!(mirrors, vec!["https://gh-proxy.com", "https://mirror.example.com"]);
        assert!(ghspeed_mirrors_from(&dir.join("missing")).is_empty());
    }

    #[test]
    fn explicit_mirror_or_direct_skip_ghspeed_pool() {
        let url = "https://github.com/Niko1221/Strata/releases/latest/download/install.ps1";
        assert_eq!(
            github_url_candidates(url, "https://gh-proxy.com"),
            vec![
                format!("https://gh-proxy.com/{url}"),
                url.to_string()
            ]
        );
        assert_eq!(github_url_candidates(url, "direct"), vec![url.to_string()]);
        assert_eq!(
            github_url_candidates("https://example.com/x", "ghspeed"),
            vec!["https://example.com/x".to_string()]
        );
    }

    #[test]
    fn mirror_prefix_list_respects_mode() {
        assert_eq!(github_mirror_prefixes("direct"), Vec::<String>::new());
        assert_eq!(
            github_mirror_prefixes("https://gh-proxy.com/"),
            vec!["https://gh-proxy.com".to_string()]
        );
    }
}
