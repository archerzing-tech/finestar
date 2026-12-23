use base64::Engine;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct Secrets {
    pub api_key: Option<String>,
    pub internal_key: Option<String>,
    #[serde(default)]
    pub remote_keys: std::collections::BTreeMap<String, String>,
}

pub struct SecretFile {
    path: PathBuf,
}

impl SecretFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Secrets {
        match std::fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
            Err(_) => Secrets::default(),
        }
    }

    pub fn save(&self, secrets: &Secrets) -> Result<(), String> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("无法创建配置目录：{e}"))?;
        }
        let json = serde_json::to_vec_pretty(secrets).map_err(|e| format!("无法序列化密钥：{e}"))?;
        std::fs::write(&self.path, json).map_err(|e| format!("无法写入密钥文件：{e}"))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

pub fn generate_key() -> String {
    let mut bytes = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut bytes);
    format!("fsk_{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes))
}

pub fn mask_key(key: &str) -> String {
    if key.len() <= 10 {
        return "••••".into();
    }
    format!("{}…{}", &key[..7], &key[key.len() - 4..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_keys_have_prefix_and_entropy() {
        let a = generate_key();
        let b = generate_key();
        assert!(a.starts_with("fsk_"));
        assert!(a.len() > 40);
        assert_ne!(a, b);
    }

    #[test]
    fn secret_file_roundtrip() {
        let dir = std::env::temp_dir().join("finestar-tests");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("secrets-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let file = SecretFile::new(path.clone());
        let secrets = Secrets { api_key: Some("fsk_x".into()), internal_key: Some("int".into()), ..Default::default() };
        file.save(&secrets).unwrap();
        assert_eq!(file.load(), secrets);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn masks_keys() {
        assert_eq!(mask_key("fsk_abcdefghijklmnop"), "fsk_abc…mnop");
        assert_eq!(mask_key("short"), "••••");
    }
}
