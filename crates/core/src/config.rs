use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

fn default_hf_endpoint() -> String {
    crate::accel::DEFAULT_HF_ENDPOINT.into()
}

fn default_github_mirror() -> String {
    crate::accel::GITHUB_MIRROR_AUTO.into()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppConfig {
    pub local_port: u16,
    pub remote_ingress_port: u16,
    pub serve_port: u16,
    pub upstream_url: String,
    pub internal_api_key: Option<String>,
    pub model_name: String,
    pub model_path: String,
    /// Path to a Strata run config used by `strata serve --profile`.
    #[serde(default)]
    pub model_profile: String,
    /// Selected local library model id (`strata:<name>` / `gguf:<path>` / `manual:<path>`).
    #[serde(default)]
    pub model_id: String,
    /// Model folder to scan for GGUF files; empty means auto-detect (LocModel).
    #[serde(default)]
    pub models_dir: String,
    /// Folder for downloaded engines (llama.cpp, Strata, tela, FFmpeg);
    /// empty means the app data directory default.
    #[serde(default)]
    pub engines_dir: String,
    /// Engine preference: `auto`, `strata`, `llama.cpp` or `maya`.
    #[serde(default)]
    pub engine: String,
    /// llama-server binary (name or full path).
    #[serde(default)]
    pub llama_bin: String,
    #[serde(default)]
    pub llama_args: Vec<String>,
    /// Project Maya launcher (`maya.py`, `maya.sh` or full path); empty = auto-detect.
    #[serde(default)]
    pub maya_bin: String,
    #[serde(default)]
    pub maya_args: Vec<String>,
    /// GitHub acceleration mode: `ghspeed` (default, follow local GHSpeed's
    /// measured mirror pool), `direct`, or a fixed proxy prefix URL.
    #[serde(default = "default_github_mirror")]
    pub github_mirror: String,
    /// Hugging Face endpoint passed as `HF_ENDPOINT`; empty = direct.
    #[serde(default = "default_hf_endpoint")]
    pub hf_endpoint: String,
    pub strata_bin: String,
    pub strata_args: Vec<String>,
    pub remote_enabled: bool,
    pub api_key_required: bool,
    pub language: String,
    pub startup_timeout_secs: u64,
    pub tailscale_bin: String,
    /// Optional mirror base URL that serves the same paths as https://pkgs.tailscale.com.
    /// Empty means use the official site only. Used as a fallback when the official site fails or is slow.
    #[serde(default)]
    pub tailscale_mirror: String,
    /// Optional local Tailscale installer file (.msi/.exe on Windows, .pkg on macOS).
    /// When set, it is used instead of downloading an installer.
    #[serde(default)]
    pub tailscale_installer: String,
    #[serde(default)]
    pub autostart_app: bool,
    #[serde(default)]
    pub autostart_service: bool,
    /// Optional: tune the Strata engine on this computer before the first start and reuse the saved result.
    #[serde(default)]
    pub tune_before_start: bool,
    /// Media workspace (`tela`) binary name or absolute path.
    #[serde(default = "default_media_tela_bin")]
    pub media_tela_bin: String,
    /// Media model root (`TELA_MODELS`); empty means `~/.tela/models`.
    #[serde(default)]
    pub media_models_dir: String,
    /// Media output root; empty means `<data_dir>/media/outputs`.
    #[serde(default)]
    pub media_output_dir: String,
    /// `exclusive` (one GPU per engine, default) or `partition` (LLM and media use different GPUs).
    #[serde(default = "default_media_gpu_mode")]
    pub media_gpu_mode: String,
    #[serde(default)]
    pub media_gpu_device: Option<u32>,
    #[serde(default)]
    pub llm_gpu_device: Option<u32>,
    #[serde(default)]
    pub media_auto_yield: bool,
    #[serde(default)]
    pub media_ffmpeg_dir: String,
    #[serde(default)]
    pub media_vram_budget_gb: Option<u32>,
    #[serde(default)]
    pub media_setup_done: bool,
    #[serde(default = "default_media_remote_max_queued")]
    pub media_remote_max_queued: u32,
    #[serde(default = "default_media_remote_priority")]
    pub media_remote_priority: i64,
    #[serde(default = "default_media_upload_max_mb")]
    pub media_upload_max_mb: u64,
    #[serde(default)]
    pub public_enabled: bool,
    #[serde(default = "default_close_behavior")]
    pub close_behavior: String,
    #[serde(default = "default_log_retention_days")]
    pub log_retention_days: u32,
    #[serde(default)]
    pub remote_hosts: Vec<RemoteHost>,
    #[serde(default)]
    pub active_remote_id: String,
    #[serde(default = "default_download_proxy")]
    pub download_proxy: String,
    #[serde(default = "default_download_concurrency")]
    pub download_concurrency: u32,
    /// Parallel HTTP Range connections per file (1–16, default 8).
    #[serde(default = "default_download_segments")]
    pub download_segments: u32,
    /// Remote ingress port for which the user already approved the Windows
    /// firewall fix, plus the executable path that owns that allow rule.
    #[serde(default)]
    pub remote_firewall_port: u16,
    #[serde(default)]
    pub remote_firewall_exe: String,
}

fn default_media_tela_bin() -> String {
    "tela".into()
}

fn default_media_gpu_mode() -> String {
    "exclusive".into()
}

fn default_media_remote_max_queued() -> u32 {
    8
}

fn default_media_remote_priority() -> i64 {
    10
}

fn default_media_upload_max_mb() -> u64 {
    1024
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteHost {
    pub id: String,
    pub name: String,
    pub root_url: String,
}

fn default_close_behavior() -> String {
    "quit".into()
}

fn default_log_retention_days() -> u32 {
    14
}

fn default_download_proxy() -> String {
    "system".into()
}

fn default_download_concurrency() -> u32 {
    1
}

fn default_download_segments() -> u32 {
    8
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
            model_profile: String::new(),
            model_id: String::new(),
            models_dir: String::new(),
            engines_dir: String::new(),
            engine: "auto".into(),
            llama_bin: "llama-server".into(),
            llama_args: vec![
                "-m".into(),
                "{model}".into(),
                "--host".into(),
                "127.0.0.1".into(),
                "--port".into(),
                "{port}".into(),
                "-c".into(),
                "4096".into(),
                "--alias".into(),
                "{name}".into(),
            ],
            maya_bin: String::new(),
            maya_args: vec![
                "--config".into(),
                "{profile}".into(),
                "--port".into(),
                "{port}".into(),
            ],
            github_mirror: crate::accel::GITHUB_MIRROR_AUTO.into(),
            hf_endpoint: crate::accel::DEFAULT_HF_ENDPOINT.into(),
            strata_bin: "strata".into(),
            strata_args: vec![
                "serve".into(),
                "--profile".into(),
                "{profile}".into(),
                "--host".into(),
                "127.0.0.1".into(),
                "--port".into(),
                "{port}".into(),
            ],
            remote_enabled: false,
            api_key_required: false,
            language: "zh".into(),
            startup_timeout_secs: 300,
            tailscale_bin: "tailscale".into(),
            tailscale_mirror: String::new(),
            tailscale_installer: String::new(),
            autostart_app: false,
            autostart_service: false,
            tune_before_start: false,
            media_tela_bin: default_media_tela_bin(),
            media_models_dir: String::new(),
            media_output_dir: String::new(),
            media_gpu_mode: default_media_gpu_mode(),
            media_gpu_device: None,
            llm_gpu_device: None,
            media_auto_yield: false,
            media_ffmpeg_dir: String::new(),
            media_vram_budget_gb: None,
            media_setup_done: false,
            media_remote_max_queued: default_media_remote_max_queued(),
            media_remote_priority: default_media_remote_priority(),
            media_upload_max_mb: default_media_upload_max_mb(),
            public_enabled: false,
            close_behavior: default_close_behavior(),
            log_retention_days: default_log_retention_days(),
            remote_hosts: Vec::new(),
            active_remote_id: String::new(),
            download_proxy: default_download_proxy(),
            download_concurrency: default_download_concurrency(),
            download_segments: default_download_segments(),
            remote_firewall_port: 0,
            remote_firewall_exe: String::new(),
        }
    }
}

/// Virtual / tunnel adapter names that must not be advertised as the LAN address.
const VIRTUAL_ADAPTER_HINTS: &[&str] = &[
    "vethernet", "hyper-v", "virtual", "vmware", "virtualbox", "vbox", "docker", "wsl",
    "loopback", "tailscale", "zerotier", "clash", "mihomo", "sing-box", "wireguard",
    "openvpn", "anyconnect", "bluetooth", "teredo", "isatap", "default switch", "npcap",
    "wan miniport", "pseudo", "tap-windows",
];

fn is_virtual_adapter_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    VIRTUAL_ADAPTER_HINTS.iter().any(|hint| lower.contains(hint))
}

#[cfg(windows)]
fn windows_lan_addresses() -> (Option<std::net::Ipv4Addr>, Option<std::net::Ipv6Addr>) {
    use std::net::{Ipv4Addr, Ipv6Addr};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER,
        GAA_FLAG_SKIP_MULTICAST, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{
        AF_INET, AF_INET6, SOCKADDR_IN, SOCKADDR_IN6,
    };

    unsafe fn wide_to_string(ptr: *const u16) -> String {
        if ptr.is_null() {
            return String::new();
        }
        let mut len = 0usize;
        while *ptr.add(len) != 0 && len < 512 {
            len += 1;
        }
        let slice = std::slice::from_raw_parts(ptr, len);
        String::from_utf16_lossy(slice)
    }

    let mut v4 = None;
    let mut v6 = None;
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size: u32 = 16 * 1024;
    let mut buf: Vec<u8> = Vec::new();
    for _ in 0..4 {
        buf.resize(size as usize, 0);
        let ret = unsafe {
            GetAdaptersAddresses(
                0,
                flags,
                std::ptr::null(),
                buf.as_mut_ptr() as *mut IP_ADAPTER_ADDRESSES_LH,
                &mut size,
            )
        };
        if ret == 0 {
            break;
        }
        if ret == 111 && (size as usize) > buf.len() {
            continue;
        }
        return (None, None);
    }
    let mut adapter = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
    while !adapter.is_null() {
        let a = unsafe { &*adapter };
        let friendly = unsafe { wide_to_string(a.FriendlyName) };
        let description = unsafe { wide_to_string(a.Description) };
        let eligible = a.OperStatus == IfOperStatusUp
            && !is_virtual_adapter_name(&friendly)
            && !is_virtual_adapter_name(&description)
            && a.IfType != 24
            && a.IfType != 131
            && a.IfType != 53
            && a.IfType != 23;
        if eligible {
            let mut uc = a.FirstUnicastAddress;
            while !uc.is_null() {
                let u = unsafe { &*uc };
                let sa = u.Address.lpSockaddr;
                if !sa.is_null() {
                    let family = unsafe { (*sa).sa_family };
                    if v4.is_none() && family == AF_INET && u.Address.iSockaddrLength as usize >= std::mem::size_of::<SOCKADDR_IN>() {
                        let sin = unsafe { &*(sa as *const SOCKADDR_IN) };
                        let b = unsafe { sin.sin_addr.S_un.S_un_b };
                        let ip = Ipv4Addr::new(b.s_b1, b.s_b2, b.s_b3, b.s_b4);
                        if !ip.is_loopback() && !ip.is_link_local() && !ip.is_unspecified() {
                            v4 = Some(ip);
                        }
                    } else if v6.is_none() && family == AF_INET6 && u.Address.iSockaddrLength as usize >= std::mem::size_of::<SOCKADDR_IN6>() {
                        let sin6 = unsafe { &*(sa as *const SOCKADDR_IN6) };
                        let bytes = unsafe { sin6.sin6_addr.u.Byte };
                        let ip = Ipv6Addr::from(bytes);
                        let link_local = (ip.segments()[0] & 0xffc0) == 0xfe80;
                        if !ip.is_loopback() && !ip.is_unspecified() && !link_local {
                            v6 = Some(ip);
                        }
                    }
                }
                uc = u.Next;
            }
        }
        adapter = a.Next;
    }
    (v4, v6)
}

/// Detect the machine's LAN IPv4 address. Uses a UDP route lookup only; no
/// packets are sent (non-Windows fallback).
pub fn lan_ipv4() -> Option<std::net::Ipv4Addr> {
    #[cfg(windows)]
    {
        return windows_lan_addresses().0;
    }
    #[cfg(not(windows))]
    {
        use std::net::{IpAddr, UdpSocket};
        for target in ["8.8.8.8:80", "10.255.255.255:9", "192.168.1.1:80"] {
            let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
                continue;
            };
            if sock.connect(target).is_err() {
                continue;
            }
            if let Ok(addr) = sock.local_addr() {
                if let IpAddr::V4(ip) = addr.ip() {
                    if !ip.is_loopback() && !ip.is_unspecified() {
                        return Some(ip);
                    }
                }
            }
        }
        None
    }
}

/// Detect the machine's LAN IPv6 address (global or ULA, never link-local).
pub fn lan_ipv6() -> Option<std::net::Ipv6Addr> {
    #[cfg(windows)]
    {
        return windows_lan_addresses().1;
    }
    #[cfg(not(windows))]
    {
        use std::net::{IpAddr, UdpSocket};
        for target in ["[2001:4860:4860::8888]:53", "[2606:4700:4700::1111]:53"] {
            let Ok(sock) = UdpSocket::bind("[::]:0") else {
                continue;
            };
            if sock.connect(target).is_err() {
                continue;
            }
            if let Ok(addr) = sock.local_addr() {
                if let IpAddr::V6(ip) = addr.ip() {
                    let link_local = (ip.segments()[0] & 0xffc0) == 0xfe80;
                    if !ip.is_loopback() && !ip.is_unspecified() && !link_local {
                        return Some(ip);
                    }
                }
            }
        }
        None
    }
}

impl AppConfig {
    pub fn local_addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.local_port))
    }

    /// Folder chosen by the user for downloaded engines, if any.
    pub fn engines_root(&self) -> Option<std::path::PathBuf> {
        let dir = self.engines_dir.trim();
        if dir.is_empty() {
            None
        } else {
            Some(std::path::PathBuf::from(dir))
        }
    }

    /// Local gateway listens on all interfaces so LAN clients can reach it.
    pub fn gateway_bind_addr(&self) -> SocketAddr {
        SocketAddr::from(([0, 0, 0, 0], self.local_port))
    }

    pub fn remote_ingress_addr(&self) -> SocketAddr {
        SocketAddr::from(([127, 0, 0, 1], self.remote_ingress_port))
    }

    pub fn local_base_url(&self) -> String {
        format!("http://127.0.0.1:{}/v1", self.local_port)
    }

    pub fn lan_base_url(&self) -> Option<String> {
        if let Some(ip) = lan_ipv4() {
            return Some(format!("http://{ip}:{}/v1", self.local_port));
        }
        self.lan_base_url_v6()
    }

    pub fn lan_base_url_v6(&self) -> Option<String> {
        lan_ipv6().map(|ip| format!("http://[{ip}]:{}/v1", self.local_port))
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
            .map(|a| {
                a.replace("{port}", port)
                    .replace("{model}", &self.model_path)
                    .replace("{profile}", &self.model_profile)
            })
            .collect()
    }

    /// Whether the launch template needs a Strata run config (`{profile}`).
    pub fn launch_needs_profile(&self) -> bool {
        self.strata_args.iter().any(|a| a.contains("{profile}"))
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
        self.media_tela_bin = self.media_tela_bin.trim().to_string();
        if self.media_tela_bin.is_empty() {
            self.media_tela_bin = default_media_tela_bin();
        }
        self.media_models_dir = self.media_models_dir.trim().to_string();
        self.media_output_dir = self.media_output_dir.trim().to_string();
        self.media_ffmpeg_dir = self.media_ffmpeg_dir.trim().to_string();
        if self.media_gpu_mode != "partition" {
            self.media_gpu_mode = default_media_gpu_mode();
        }
        if self.media_remote_max_queued == 0 {
            self.media_remote_max_queued = default_media_remote_max_queued();
        }
        if self.media_upload_max_mb == 0 {
            self.media_upload_max_mb = default_media_upload_max_mb();
        }
        self.models_dir = self.models_dir.trim().to_string();
        self.engines_dir = self.engines_dir.trim().to_string();
        self.engine = self.engine.trim().to_ascii_lowercase();
        if !matches!(self.engine.as_str(), "auto" | "strata" | "llama.cpp" | "llamacpp" | "maya") {
            self.engine = "auto".into();
        }
        if self.engine == "llamacpp" {
            self.engine = "llama.cpp".into();
        }
        self.llama_bin = self.llama_bin.trim().to_string();
        if self.llama_bin.is_empty() {
            self.llama_bin = AppConfig::default().llama_bin;
        }
        if self.llama_args.is_empty() {
            self.llama_args = AppConfig::default().llama_args;
        }
        self.maya_bin = self.maya_bin.trim().to_string();
        if self.maya_args.is_empty() {
            self.maya_args = AppConfig::default().maya_args;
        }
        if self.strata_args.is_empty() {
            self.strata_args = AppConfig::default().strata_args;
        }
        // Migrate the pre-profile default template to the current one.
        const LEGACY_ARGS: [&str; 7] = [
            "serve", "--host", "127.0.0.1", "--port", "{port}", "--model", "{model}",
        ];
        if self.strata_args.len() == LEGACY_ARGS.len()
            && self.strata_args.iter().zip(LEGACY_ARGS).all(|(a, b)| a == b)
        {
            self.strata_args = AppConfig::default().strata_args;
        }
        self.github_mirror = self.github_mirror.trim().trim_end_matches('/').to_string();
        let mirror = self.github_mirror.to_ascii_lowercase();
        if mirror.is_empty() || mirror == "auto" {
            self.github_mirror = crate::accel::GITHUB_MIRROR_AUTO.into();
        } else if mirror == crate::accel::GITHUB_MIRROR_AUTO || mirror == crate::accel::GITHUB_MIRROR_DIRECT {
            self.github_mirror = mirror;
        } else if !self.github_mirror.starts_with("http://") && !self.github_mirror.starts_with("https://") {
            self.github_mirror = crate::accel::GITHUB_MIRROR_AUTO.into();
        }
        self.hf_endpoint = self.hf_endpoint.trim().trim_end_matches('/').to_string();
        if self.hf_endpoint.is_empty() {
            self.hf_endpoint = crate::accel::DEFAULT_HF_ENDPOINT.into();
        } else if !self.hf_endpoint.starts_with("http://") && !self.hf_endpoint.starts_with("https://") {
            self.hf_endpoint = crate::accel::DEFAULT_HF_ENDPOINT.into();
        }
        if self.strata_bin.trim().is_empty() {
            self.strata_bin = "strata".into();
        }
        if self.tailscale_bin.trim().is_empty() {
            self.tailscale_bin = "tailscale".into();
        }
        self.tailscale_mirror = self.tailscale_mirror.trim().trim_end_matches('/').to_string();
        if !self.tailscale_mirror.is_empty()
            && !self.tailscale_mirror.starts_with("http://")
            && !self.tailscale_mirror.starts_with("https://")
        {
            self.tailscale_mirror.clear();
        }
        self.tailscale_installer = self.tailscale_installer.trim().to_string();
        if self.startup_timeout_secs == 0 || self.startup_timeout_secs == 15 {
            self.startup_timeout_secs = 300;
        }
        if self.close_behavior != "tray" {
            self.close_behavior = default_close_behavior();
        }
        self.log_retention_days = self.log_retention_days.clamp(1, 90);
        for host in &mut self.remote_hosts {
            host.id = host.id.trim().to_string();
            host.name = host.name.trim().to_string();
            host.root_url = host.root_url.trim().trim_end_matches('/').to_string();
        }
        self.remote_hosts
            .retain(|h| !h.id.is_empty() && !h.root_url.is_empty());
        self.active_remote_id = self.active_remote_id.trim().to_string();
        if !self.remote_hosts.iter().any(|h| h.id == self.active_remote_id) {
            self.active_remote_id.clear();
        }
        self.download_proxy = self.download_proxy.trim().to_string();
        let proxy_lower = self.download_proxy.to_ascii_lowercase();
        if proxy_lower.is_empty() || proxy_lower == "system" {
            self.download_proxy = default_download_proxy();
        } else if proxy_lower == "direct" {
            self.download_proxy = "direct".into();
        } else if !(proxy_lower.starts_with("http://")
            || proxy_lower.starts_with("https://")
            || proxy_lower.starts_with("socks5://")
            || proxy_lower.starts_with("socks5h://"))
        {
            self.download_proxy = default_download_proxy();
        }
        self.download_concurrency = self.download_concurrency.clamp(1, 8);
        self.download_segments = self.download_segments.clamp(1, 16);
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
        c.model_profile = "/profiles/qwen.json".into();
        c.upstream_url = "http://127.0.0.1:9123".into();
        let args = c.expanded_strata_args();
        assert!(args.contains(&"9123".to_string()));
        assert!(args.contains(&"/profiles/qwen.json".to_string()));
        assert!(!args.iter().any(|a| a.contains('{')));
        assert!(c.launch_needs_profile());
    }

    #[test]
    fn migrates_legacy_default_args_to_profile_template() {
        let mut c = AppConfig::default();
        c.strata_args = vec![
            "serve".into(),
            "--host".into(),
            "127.0.0.1".into(),
            "--port".into(),
            "{port}".into(),
            "--model".into(),
            "{model}".into(),
        ];
        let c = c.sanitize();
        assert_eq!(c.strata_args, AppConfig::default().strata_args);
        assert!(c.launch_needs_profile());
    }

    #[test]
    fn new_fields_default_when_absent() {
        let json = serde_json::to_value(AppConfig::default()).unwrap();
        let mut obj = json.as_object().unwrap().clone();
        obj.remove("model_profile");
        obj.remove("model_id");
        obj.remove("models_dir");
        obj.remove("engines_dir");
        obj.remove("github_mirror");
        obj.remove("hf_endpoint");
        let parsed: AppConfig = serde_json::from_value(serde_json::Value::Object(obj)).unwrap();
        assert_eq!(parsed.model_profile, "");
        assert_eq!(parsed.model_id, "");
        assert_eq!(parsed.models_dir, "");
        assert_eq!(parsed.engines_dir, "");
        assert!(parsed.engines_root().is_none());
        assert_eq!(parsed.github_mirror, crate::accel::GITHUB_MIRROR_AUTO);
        assert_eq!(parsed.hf_endpoint, crate::accel::DEFAULT_HF_ENDPOINT);
    }

    #[test]
    fn sanitize_normalises_mirror_settings() {
        let mut c = AppConfig::default();
        c.github_mirror = " https://gh-proxy.com/ ".into();
        c.hf_endpoint = "https://hf-mirror.com/".into();
        c.engines_dir = "  D:\\FineStar-Engines  ".into();
        let c = c.sanitize();
        assert_eq!(c.github_mirror, "https://gh-proxy.com");
        assert_eq!(c.hf_endpoint, "https://hf-mirror.com");
        assert_eq!(c.engines_dir, "D:\\FineStar-Engines");
        assert_eq!(c.engines_root(), Some(std::path::PathBuf::from("D:\\FineStar-Engines")));

        let mut c = AppConfig::default();
        c.github_mirror = "not a url".into();
        c.hf_endpoint = "   ".into();
        let c = c.sanitize();
        assert_eq!(c.github_mirror, crate::accel::GITHUB_MIRROR_AUTO);
        assert_eq!(c.hf_endpoint, crate::accel::DEFAULT_HF_ENDPOINT);

        let mut c = AppConfig::default();
        c.github_mirror = "".into();
        assert_eq!(c.sanitize().github_mirror, crate::accel::GITHUB_MIRROR_AUTO);

        let mut c = AppConfig::default();
        c.github_mirror = "Direct".into();
        assert_eq!(c.sanitize().github_mirror, crate::accel::GITHUB_MIRROR_DIRECT);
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
