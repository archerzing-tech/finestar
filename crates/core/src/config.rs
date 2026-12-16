use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    pub local_port: u16,
    pub remote_ingress_port: u16,
    pub serve_port: u16,
    pub upstream_url: String,
    pub internal_api_key: Option<String>,
    pub model_name: String,
    pub model_path: String,
    pub strata_bin: String,
    pub strata_args: Vec<String>,
    pub remote_enabled: bool,
    pub api_key_required: bool,
    pub language: String,
    pub startup_timeout_secs: u64,
    pub tailscale_bin: String,
    #[serde(default)]
    pub autostart_app: bool,
    #[serde(default)]
    pub autostart_service: bool,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            local_port: 18400,
            remote_ingress_port: 18401,
            serve_port: 8443,
            upstream_url: "http://127.0.0.1:8080".into(),
            internal_api_key: None,
            model_name: String::new(),
            model_path: String::new(),
            strata_bin: "strata".into(),
            strata_args: vec![
                "serve".into(),
                "--host".into(),
                "127.0.0.1".into(),
                "--port".into(),
                "{port}".into(),
                "--model".into(),
                "{model}".into(),
            ],
            remote_enabled: false,
            api_key_required: false,
            language: "zh".into(),
            startup_timeout_secs: 15,
            tailscale_bin: "tailscale".into(),
            autostart_app: false,
            autostart_service: false,
        }
    }
}

impl AppConfig {
    pub fn local_addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.local_port))
    }

    pub fn remote_ingress_addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.remote_ingress_port))
    }

    pub fn local_base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.local_port)
    }

    pub fn shadow_root_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.local_port)
    }

    pub fn upstream_candidates(&self) -> Vec<String> {
        let base = self.upstream_url.trim_end_matches('/').to_string();
        let host = self
            .upstream_url
            .split("://")
            .nth(1)
            .and_then(|rest| rest.split('/').next())
            .unwrap_or("127.0.0.1:8080");
        vec![base, format!("http://{host}"), format!("http://{host}/v1")]
    }

    pub fn expanded_strata_args(&self) -> Vec<String> {
        let port = self
            .upstream_url
            .rsplit(':')
            .next()
            .filter(|p| p.chars().all(|c| c.is_ascii_digit()))
            .unwrap_or("8080");
        self.strata_args
            .iter()
            .map(|a| a.replace("{port}", port).replace("{model}", &self.model_path))
            .collect()
    }

    pub fn sanitize(mut self) -> Self {
        if self.local_port < 1024 {
            self.local_port = 18400;
        }
        if self.remote_ingress_port == self.local_port {
            self.remote_ingress_port = self.local_port + 1;
        }
        if self.language != "en" {
            self.language = "zh".into();
        }
        if self.strata_args.is_empty() {
            self.strata_args = AppConfig::default().strata_args;
        }
        if self.strata_bin.trim().is_empty() {
            self.strata_bin = "strata".into();
        }
        if self.tailscale_bin.trim().is_empty() {
            self.tailscale_bin = "tailscale".into();
        }
        if self.startup_timeout_secs == 0 {
            self.startup_timeout_secs = 15;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_design() {
        let c = AppConfig::default();
        assert_eq!(c.local_port, 18400);
        assert_eq!(c.remote_ingress_port, 18401);
        assert_eq!(c.serve_port, 8443);
        assert_eq!(c.local_base_url(), "http://127.0.0.1:18400/v1");
        assert!(!c.api_key_required);
        assert!(!c.remote_enabled);
    }

    #[test]
    fn expands_template_args() {
        let mut c = AppConfig::default();
        c.model_path = "/models/qwen.gguf".into();
        c.upstream_url = "http://127.0.0.1:9123".into();
        let args = c.expanded_strata_args();
        assert!(args.contains(&"9123".to_string()));
        assert!(args.contains(&"/models/qwen.gguf".to_string()));
        assert!(!args.iter().any(|a| a.contains('{')));
    }

    #[test]
    fn sanitize_fixes_conflicts() {
        let mut c = AppConfig::default();
        c.remote_ingress_port = c.local_port;
        c.language = "fr".into();
        c.strata_args.clear();
        c.strata_bin = "  ".into();
        let c = c.sanitize();
        assert_ne!(c.remote_ingress_port, c.local_port);
        assert_eq!(c.language, "zh");
        assert_eq!(c.strata_bin, "strata");
        assert!(!c.strata_args.is_empty());
    }
}
