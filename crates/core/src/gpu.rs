use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GpuOwner {
    Llm,
    Media,
}

impl GpuOwner {
    pub fn as_str(self) -> &'static str {
        match self {
            GpuOwner::Llm => "llm",
            GpuOwner::Media => "media",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct GpuLease {
    pub owner: GpuOwner,
    pub device: u32,
    pub pid: Option<u32>,
    pub label: String,
    pub acquired_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq, Eq)]
pub struct GpuInfo {
    pub index: u32,
    pub name: String,
    pub vram_total_mb: u64,
    pub vram_used_mb: u64,
    pub arch: Option<String>,
}

#[derive(Clone, Debug)]
pub enum LeaseResult {
    Granted(GpuLease),
    Busy { holder: GpuLease },
}

pub struct GpuArbiter {
    state_path: PathBuf,
    leases: Mutex<Vec<GpuLease>>,
    gpus: Mutex<Vec<GpuInfo>>,
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn process_alive(pid: u32) -> bool {
    if pid == std::process::id() {
        return true;
    }
    #[cfg(target_os = "linux")]
    {
        Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        false
    }
}

pub fn parse_nvidia_gpu_list(output: &str) -> Vec<GpuInfo> {
    let mut out = Vec::new();
    for line in output.lines() {
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if cols.len() < 4 {
            continue;
        }
        let Ok(index) = cols[0].parse::<u32>() else {
            continue;
        };
        let name = cols[1].to_string();
        let vram_total_mb = cols[2].parse::<u64>().unwrap_or(0);
        let vram_used_mb = cols[3].parse::<u64>().unwrap_or(0);
        let arch = cols
            .get(4)
            .filter(|v| !v.is_empty() && **v != "N/A")
            .map(|v| format!("sm_{}", v.replace('.', "")));
        out.push(GpuInfo {
            index,
            name,
            vram_total_mb,
            vram_used_mb,
            arch,
        });
    }
    out
}

fn query_gpus() -> Vec<GpuInfo> {
    let query = |fields: &str| {
        let mut cmd = std::process::Command::new("nvidia-smi");
        cmd.args([
            "--query-gpu",
            fields,
            "--format=csv,noheader,nounits",
        ]);
        crate::process::std_no_window(&mut cmd);
        cmd.output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    };
    if let Some(out) = query("index,name,memory.total,memory.used,compute_cap") {
        let list = parse_nvidia_gpu_list(&out);
        if !list.is_empty() {
            return list;
        }
    }
    query("index,name,memory.total,memory.used")
        .map(|out| parse_nvidia_gpu_list(&out))
        .unwrap_or_default()
}

impl GpuArbiter {
    pub fn new(data_dir: &Path) -> Self {
        let state_path = data_dir.join("gpu_leases.json");
        let mut leases: Vec<GpuLease> = std::fs::read(&state_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        leases.retain(|l| l.pid.map(process_alive).unwrap_or(true));
        let arbiter = Self {
            state_path,
            leases: Mutex::new(leases),
            gpus: Mutex::new(Vec::new()),
        };
        arbiter.save();
        arbiter
    }

    fn save(&self) {
        let list = self.leases.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Ok(text) = serde_json::to_string_pretty(&list) {
            let tmp = self.state_path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &self.state_path);
            }
        }
    }

    pub fn refresh_gpus(&self) -> Vec<GpuInfo> {
        let list = query_gpus();
        *self.gpus.lock().unwrap_or_else(|e| e.into_inner()) = list.clone();
        list
    }

    pub fn gpus(&self) -> Vec<GpuInfo> {
        self.gpus.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn leases(&self) -> Vec<GpuLease> {
        self.leases.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn holder(&self, device: u32) -> Option<GpuLease> {
        self.leases
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|l| l.device == device)
            .cloned()
    }

    pub fn has_owner(&self, owner: GpuOwner) -> bool {
        self.leases
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|l| l.owner == owner)
    }

    pub fn request(&self, owner: GpuOwner, device: u32, label: impl Into<String>) -> LeaseResult {
        let mut leases = self.leases.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = leases.iter_mut().find(|l| l.device == device && l.owner == owner) {
            existing.label = label.into();
            existing.pid = Some(std::process::id());
            let lease = existing.clone();
            drop(leases);
            self.save();
            return LeaseResult::Granted(lease);
        }
        if let Some(holder) = leases.iter().find(|l| l.device == device) {
            return LeaseResult::Busy {
                holder: holder.clone(),
            };
        }
        let lease = GpuLease {
            owner,
            device,
            pid: Some(std::process::id()),
            label: label.into(),
            acquired_at: now_secs(),
        };
        leases.push(lease.clone());
        drop(leases);
        self.save();
        LeaseResult::Granted(lease)
    }

    pub fn update_label(&self, owner: GpuOwner, device: u32, label: impl Into<String>) {
        {
            let mut leases = self.leases.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(l) = leases.iter_mut().find(|l| l.owner == owner && l.device == device) {
                l.label = label.into();
            }
        }
        self.save();
    }

    pub fn release(&self, owner: GpuOwner, device: u32) {
        {
            let mut leases = self.leases.lock().unwrap_or_else(|e| e.into_inner());
            leases.retain(|l| !(l.owner == owner && l.device == device));
        }
        self.save();
    }

    pub fn release_owner(&self, owner: GpuOwner) {
        {
            let mut leases = self.leases.lock().unwrap_or_else(|e| e.into_inner());
            leases.retain(|l| l.owner != owner);
        }
        self.save();
    }

    pub fn release_all(&self) {
        self.leases.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.save();
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct GpuView {
    pub mode: String,
    pub llm_device: u32,
    pub media_device: u32,
    pub leases: Vec<GpuLease>,
    pub gpus: Vec<GpuInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "finestar-gpu-test-{tag}-{}-{}",
            std::process::id(),
            rand::random::<u32>()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parses_nvidia_smi_list() {
        let text = "0, NVIDIA GeForce RTX 4090, 24564, 1024, 8.9\n1, NVIDIA GeForce RTX 3060, 12288, 0, 8.6\n";
        let list = parse_nvidia_gpu_list(text);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "NVIDIA GeForce RTX 4090");
        assert_eq!(list[0].vram_total_mb, 24564);
        assert_eq!(list[0].arch.as_deref(), Some("sm_89"));
        assert_eq!(list[1].index, 1);
    }

    #[test]
    fn lease_blocks_other_owner_and_releases() {
        let dir = temp_dir("lease");
        let arb = GpuArbiter::new(&dir);
        assert!(matches!(
            arb.request(GpuOwner::Llm, 0, "LLM 服务"),
            LeaseResult::Granted(_)
        ));
        assert!(matches!(
            arb.request(GpuOwner::Media, 0, "创作任务"),
            LeaseResult::Busy { .. }
        ));
        // Same owner re-requests are idempotent.
        assert!(matches!(
            arb.request(GpuOwner::Llm, 0, "LLM 服务"),
            LeaseResult::Granted(_)
        ));
        // Another GPU is independent.
        assert!(matches!(
            arb.request(GpuOwner::Media, 1, "创作任务"),
            LeaseResult::Granted(_)
        ));
        arb.release(GpuOwner::Llm, 0);
        assert!(matches!(
            arb.request(GpuOwner::Media, 0, "创作任务"),
            LeaseResult::Granted(_)
        ));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn leases_persist_and_stale_pid_is_dropped() {
        let dir = temp_dir("persist");
        {
            let arb = GpuArbiter::new(&dir);
            arb.request(GpuOwner::Media, 0, "创作任务");
        }
        let reopened = GpuArbiter::new(&dir);
        assert_eq!(reopened.leases().len(), 1);
        // A lease from a pid that is not us and not alive on this platform is dropped.
        let mut manual = reopened.leases();
        manual[0].pid = Some(999_999);
        std::fs::write(dir.join("gpu_leases.json"), serde_json::to_string(&manual).unwrap()).unwrap();
        let cleaned = GpuArbiter::new(&dir);
        #[cfg(target_os = "linux")]
        assert!(cleaned.leases().is_empty());
        #[cfg(not(target_os = "linux"))]
        assert!(cleaned.leases().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
