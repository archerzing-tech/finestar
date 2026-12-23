use chrono::Local;
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const MAX_RING: usize = 500;
const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogRow {
    pub ts: String,
    pub level: String,
    pub component: String,
    pub event: String,
    pub message: String,
    pub request_id: Option<String>,
}

#[derive(Clone)]
pub struct LogHub {
    inner: Arc<Mutex<VecDeque<LogRow>>>,
    path: Arc<PathBuf>,
}

impl LogHub {
    pub fn new(path: PathBuf) -> Self {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        Self {
            inner: Arc::new(Mutex::new(VecDeque::with_capacity(MAX_RING))),
            path: Arc::new(path),
        }
    }

    pub fn log(&self, level: &str, component: &str, event: &str, message: impl Into<String>) {
        let row = LogRow {
            ts: Local::now().format("%H:%M:%S").to_string(),
            level: level.to_string(),
            component: component.to_string(),
            event: event.to_string(),
            message: message.into(),
            request_id: None,
        };
        if let Ok(mut guard) = self.inner.lock() {
            if guard.len() >= MAX_RING {
                guard.pop_front();
            }
            guard.push_back(row.clone());
        }
        if let Ok(meta) = std::fs::metadata(self.path.as_path()) {
            if meta.len() >= MAX_LOG_BYTES {
                let mut backup = self.path.as_os_str().to_os_string();
                backup.push(".1");
                let backup = PathBuf::from(backup);
                let _ = std::fs::remove_file(&backup);
                let _ = std::fs::rename(self.path.as_path(), &backup);
            }
        }
        if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(self.path.as_path()) {
            if let Ok(line) = serde_json::to_string(&row) {
                let _ = writeln!(file, "{}", line);
            }
        }
    }

    pub fn recent(&self, limit: usize) -> Vec<LogRow> {
        let guard = match self.inner.lock() {
            Ok(g) => g,
            Err(e) => e.into_inner(),
        };
        let mut rows: Vec<LogRow> = guard.iter().cloned().collect();
        if rows.len() > limit {
            rows = rows.split_off(rows.len() - limit);
        }
        rows.reverse();
        rows
    }

    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.clear();
        }
        let _ = std::fs::remove_file(self.path.as_path());
        let mut backup = self.path.as_os_str().to_os_string();
        backup.push(".1");
        let _ = std::fs::remove_file(PathBuf::from(backup));
    }

    pub fn path(&self) -> &PathBuf {
        &self.path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_recent_logs_and_writes_file() {
        let dir = std::env::temp_dir().join("finestar-tests");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!("logs-{}.jsonl", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let hub = LogHub::new(path.clone());
        hub.log("INFO", "app", "APP_START", "started");
        hub.log("ERROR", "gateway", "REQUEST_FAILED", "boom");
        let rows = hub.recent(10);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].event, "REQUEST_FAILED");
        assert_eq!(rows[1].message, "started");
        let content = std::fs::read_to_string(&path).unwrap();
        assert_eq!(content.lines().count(), 2);
    }
}
