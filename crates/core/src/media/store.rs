use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

pub const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS schema_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS media_jobs (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL,
  status TEXT NOT NULL,
  waiting_reason TEXT,
  recipe_json TEXT NOT NULL,
  argv_json TEXT,
  engine_version TEXT,
  model_id TEXT,
  seed INTEGER,
  progress REAL,
  phase TEXT,
  exit_code INTEGER,
  error_code TEXT,
  error_detail TEXT,
  output_path TEXT,
  priority INTEGER NOT NULL DEFAULT 0,
  source TEXT NOT NULL DEFAULT 'local',
  created_at INTEGER NOT NULL,
  started_at INTEGER,
  finished_at INTEGER,
  elapsed_ms INTEGER
);
CREATE INDEX IF NOT EXISTS media_jobs_queue ON media_jobs(status, priority, created_at);
CREATE TABLE IF NOT EXISTS media_outputs (
  id TEXT PRIMARY KEY,
  job_id TEXT NOT NULL,
  kind TEXT NOT NULL,
  path TEXT NOT NULL,
  thumb_path TEXT,
  bytes INTEGER,
  width INTEGER,
  height INTEGER,
  duration_ms INTEGER,
  starred INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS media_assets (
  id TEXT PRIMARY KEY,
  filename TEXT NOT NULL,
  mime TEXT NOT NULL,
  bytes INTEGER NOT NULL,
  sha256 TEXT,
  source TEXT NOT NULL DEFAULT 'local',
  created_at INTEGER NOT NULL
);
"#;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaJobRow {
    pub id: String,
    pub kind: String,
    pub status: String,
    pub waiting_reason: Option<String>,
    pub recipe_json: String,
    pub argv_json: Option<String>,
    pub engine_version: Option<String>,
    pub model_id: Option<String>,
    pub seed: Option<i64>,
    pub progress: Option<f64>,
    pub phase: Option<String>,
    pub exit_code: Option<i32>,
    pub error_code: Option<String>,
    pub error_detail: Option<String>,
    pub output_path: Option<String>,
    pub priority: i64,
    pub source: String,
    pub created_at: i64,
    pub started_at: Option<i64>,
    pub finished_at: Option<i64>,
    pub elapsed_ms: Option<i64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaOutputRow {
    pub id: String,
    pub job_id: String,
    pub kind: String,
    pub path: String,
    pub thumb_path: Option<String>,
    pub bytes: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub duration_ms: Option<i64>,
    pub starred: bool,
    pub created_at: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MediaAssetRow {
    pub id: String,
    pub filename: String,
    pub mime: String,
    pub bytes: i64,
    pub sha256: Option<String>,
    pub source: String,
    pub created_at: i64,
}

pub struct NewJob<'a> {
    pub id: &'a str,
    pub kind: &'a str,
    pub recipe_json: &'a str,
    pub model_id: Option<&'a str>,
    pub seed: Option<i64>,
    pub priority: i64,
    pub source: &'a str,
}

pub fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

pub struct MediaStore {
    conn: Mutex<Connection>,
}

impl MediaStore {
    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("无法创建媒体数据目录：{e}"))?;
        }
        let conn = Connection::open(path).map_err(|e| format!("无法打开媒体数据库：{e}"))?;
        conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA busy_timeout=3000;")
            .map_err(|e| format!("无法设置媒体数据库：{e}"))?;
        conn.execute_batch(SCHEMA)
            .map_err(|e| format!("无法初始化媒体数据库：{e}"))?;
        Ok(Self { conn: Mutex::new(conn) })
    }

    pub fn recover_interrupted(&self) -> Result<usize, String> {
        let conn = self.lock();
        let n = conn
            .execute(
                "UPDATE media_jobs SET status='interrupted', phase='app_restart', finished_at=?1 WHERE status IN ('preparing','running','finishing')",
                params![now_secs()],
            )
            .map_err(|e| e.to_string())?;
        Ok(n)
    }

    pub fn insert_job(&self, job: &NewJob<'_>) -> Result<MediaJobRow, String> {
        let conn = self.lock();
        let created = now_secs();
        conn
            .execute(
                "INSERT INTO media_jobs (id, kind, status, recipe_json, model_id, seed, priority, source, created_at) VALUES (?1,?2,'queued',?3,?4,?5,?6,?7,?8)",
                params![
                    job.id,
                    job.kind,
                    job.recipe_json,
                    job.model_id,
                    job.seed,
                    job.priority,
                    job.source,
                    created
                ],
            )
            .map_err(|e| format!("无法创建媒体任务：{e}"))?;
        self.get_job(job.id)?.ok_or_else(|| "任务创建失败".to_string())
    }

    fn map_job(row: &rusqlite::Row<'_>) -> rusqlite::Result<MediaJobRow> {
        Ok(MediaJobRow {
            id: row.get(0)?,
            kind: row.get(1)?,
            status: row.get(2)?,
            waiting_reason: row.get(3)?,
            recipe_json: row.get(4)?,
            argv_json: row.get(5)?,
            engine_version: row.get(6)?,
            model_id: row.get(7)?,
            seed: row.get(8)?,
            progress: row.get(9)?,
            phase: row.get(10)?,
            exit_code: row.get(11)?,
            error_code: row.get(12)?,
            error_detail: row.get(13)?,
            output_path: row.get(14)?,
            priority: row.get(15)?,
            source: row.get(16)?,
            created_at: row.get(17)?,
            started_at: row.get(18)?,
            finished_at: row.get(19)?,
            elapsed_ms: row.get(20)?,
        })
    }

    const JOB_COLS: &'static str = "id,kind,status,waiting_reason,recipe_json,argv_json,engine_version,model_id,seed,progress,phase,exit_code,error_code,error_detail,output_path,priority,source,created_at,started_at,finished_at,elapsed_ms";

    pub fn get_job(&self, id: &str) -> Result<Option<MediaJobRow>, String> {
        let conn = self.lock();
        let sql = format!("SELECT {} FROM media_jobs WHERE id=?1", Self::JOB_COLS);
        conn
            .query_row(&sql, params![id], Self::map_job)
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn list_jobs(&self, statuses: Option<&[&str]>, limit: usize) -> Result<Vec<MediaJobRow>, String> {
        let conn = self.lock();
        let mut out = Vec::new();
        let limit = limit.clamp(1, 500) as i64;
        let order = "ORDER BY CASE status WHEN 'running' THEN 0 WHEN 'preparing' THEN 0 WHEN 'finishing' THEN 0 WHEN 'queued' THEN 1 ELSE 2 END, priority ASC, created_at DESC";
        match statuses {
            Some(list) if !list.is_empty() => {
                let placeholders = (0..list.len()).map(|i| format!("?{}", i + 1)).collect::<Vec<_>>().join(",");
                let sql = format!(
                    "SELECT {} FROM media_jobs WHERE status IN ({}) {} LIMIT ?{}",
                    Self::JOB_COLS,
                    placeholders,
                    order,
                    list.len() + 1
                );
                let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
                let mut values: Vec<&dyn rusqlite::ToSql> = list.iter().map(|s| s as &dyn rusqlite::ToSql).collect();
                let lim = limit;
                values.push(&lim);
                let rows = stmt.query_map(values.as_slice(), Self::map_job).map_err(|e| e.to_string())?;
                for r in rows {
                    out.push(r.map_err(|e| e.to_string())?);
                }
            }
            _ => {
                let sql = format!("SELECT {} FROM media_jobs {} LIMIT ?1", Self::JOB_COLS, order);
                let mut stmt = conn.prepare(&sql).map_err(|e| e.to_string())?;
                let rows = stmt.query_map(params![limit], Self::map_job).map_err(|e| e.to_string())?;
                for r in rows {
                    out.push(r.map_err(|e| e.to_string())?);
                }
            }
        }
        Ok(out)
    }

    pub fn next_queued(&self) -> Result<Option<MediaJobRow>, String> {
        let conn = self.lock();
        let sql = format!(
            "SELECT {} FROM media_jobs WHERE status='queued' ORDER BY priority ASC, created_at ASC LIMIT 1",
            Self::JOB_COLS
        );
        conn
            .query_row(&sql, [], Self::map_job)
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn mark_started(&self, id: &str, argv_json: &str, engine_version: Option<&str>) -> Result<(), String> {
        let conn = self.lock();
        conn
            .execute(
                "UPDATE media_jobs SET status='running', phase='render', argv_json=?2, engine_version=?3, started_at=?4, waiting_reason=NULL, error_code=NULL, error_detail=NULL WHERE id=?1",
                params![id, argv_json, engine_version, now_secs()],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_phase(&self, id: &str, status: &str, phase: &str, waiting_reason: Option<&str>) -> Result<(), String> {
        let conn = self.lock();
        conn
            .execute(
                "UPDATE media_jobs SET status=?2, phase=?3, waiting_reason=?4 WHERE id=?1",
                params![id, status, phase, waiting_reason],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn set_progress(&self, id: &str, progress: Option<f64>, phase: Option<&str>) -> Result<(), String> {
        let conn = self.lock();
        conn
            .execute(
                "UPDATE media_jobs SET progress=COALESCE(?2, progress), phase=COALESCE(?3, phase) WHERE id=?1",
                params![id, progress, phase],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn finish_job(
        &self,
        id: &str,
        status: &str,
        exit_code: Option<i32>,
        error_code: Option<&str>,
        error_detail: Option<&str>,
        output_path: Option<&str>,
    ) -> Result<(), String> {
        let conn = self.lock();
        let now = now_secs();
        conn
            .execute(
                "UPDATE media_jobs SET status=?2, exit_code=?3, error_code=?4, error_detail=?5, output_path=?6, waiting_reason=NULL, finished_at=?7, elapsed_ms=(SELECT CASE WHEN started_at IS NULL THEN NULL ELSE (?7 - started_at) * 1000 END FROM media_jobs WHERE id=?1) WHERE id=?1",
                params![id, status, exit_code, error_code, error_detail, output_path, now],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn retry_job(&self, id: &str) -> Result<bool, String> {
        let conn = self.lock();
        let n = conn
            .execute(
                "UPDATE media_jobs SET status='queued', phase=NULL, waiting_reason=NULL, progress=NULL, exit_code=NULL, error_code=NULL, error_detail=NULL, output_path=NULL, argv_json=NULL, started_at=NULL, finished_at=NULL, elapsed_ms=NULL WHERE id=?1 AND status IN ('failed','canceled','interrupted')",
                params![id],
            )
            .map_err(|e| e.to_string())?;
        Ok(n > 0)
    }

    pub fn cancel_queued(&self, id: &str) -> Result<bool, String> {
        let conn = self.lock();
        let n = conn
            .execute(
                "UPDATE media_jobs SET status='canceled', phase='canceled', waiting_reason=NULL, finished_at=?2, error_code='canceled' WHERE id=?1 AND status='queued'",
                params![id, now_secs()],
            )
            .map_err(|e| e.to_string())?;
        Ok(n > 0)
    }

    pub fn count_active_remote(&self) -> Result<i64, String> {
        let conn = self.lock();
        conn
            .query_row(
                "SELECT COUNT(*) FROM media_jobs WHERE source <> 'local' AND status IN ('queued','preparing','running','finishing')",
                [],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())
    }

    pub fn insert_output(&self, row: &MediaOutputRow) -> Result<(), String> {
        let conn = self.lock();
        conn
            .execute(
                "INSERT OR REPLACE INTO media_outputs (id,job_id,kind,path,thumb_path,bytes,width,height,duration_ms,starred,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
                params![
                    row.id,
                    row.job_id,
                    row.kind,
                    row.path,
                    row.thumb_path,
                    row.bytes,
                    row.width,
                    row.height,
                    row.duration_ms,
                    row.starred as i64,
                    row.created_at
                ],
            )
            .map_err(|e| format!("无法保存作品记录：{e}"))?;
        Ok(())
    }

    fn map_output(row: &rusqlite::Row<'_>) -> rusqlite::Result<MediaOutputRow> {
        Ok(MediaOutputRow {
            id: row.get(0)?,
            job_id: row.get(1)?,
            kind: row.get(2)?,
            path: row.get(3)?,
            thumb_path: row.get(4)?,
            bytes: row.get(5)?,
            width: row.get(6)?,
            height: row.get(7)?,
            duration_ms: row.get(8)?,
            starred: row.get::<_, i64>(9)? != 0,
            created_at: row.get(10)?,
        })
    }

    pub fn list_outputs(
        &self,
        kind: Option<&str>,
        starred: bool,
        limit: usize,
        offset: usize,
    ) -> Result<Vec<MediaOutputRow>, String> {
        let conn = self.lock();
        let limit = limit.clamp(1, 500) as i64;
        let offset = offset as i64;
        let sql = if kind.is_some() {
            "SELECT id,job_id,kind,path,thumb_path,bytes,width,height,duration_ms,starred,created_at FROM media_outputs WHERE (?1 IS NULL OR kind=?1) AND (?2=0 OR starred=1) ORDER BY created_at DESC LIMIT ?3 OFFSET ?4"
        } else {
            "SELECT id,job_id,kind,path,thumb_path,bytes,width,height,duration_ms,starred,created_at FROM media_outputs WHERE (?2=0 OR starred=1) ORDER BY created_at DESC LIMIT ?3 OFFSET ?4"
        };
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map(params![kind, starred as i64, limit, offset], Self::map_output)
            .map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r.map_err(|e| e.to_string())?);
        }
        Ok(out)
    }

    pub fn get_output(&self, id: &str) -> Result<Option<MediaOutputRow>, String> {
        let conn = self.lock();
        conn
            .query_row(
                "SELECT id,job_id,kind,path,thumb_path,bytes,width,height,duration_ms,starred,created_at FROM media_outputs WHERE id=?1",
                params![id],
                Self::map_output,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    pub fn delete_output_record(&self, id: &str) -> Result<Option<MediaOutputRow>, String> {
        let conn = self.lock();
        let existing = self.get_output(id)?;
        if existing.is_some() {
            conn
                .execute("DELETE FROM media_outputs WHERE id=?1", params![id])
                .map_err(|e| e.to_string())?;
        }
        Ok(existing)
    }

    pub fn set_starred(&self, id: &str, starred: bool) -> Result<bool, String> {
        let conn = self.lock();
        let n = conn
            .execute(
                "UPDATE media_outputs SET starred=?2 WHERE id=?1",
                params![id, starred as i64],
            )
            .map_err(|e| e.to_string())?;
        Ok(n > 0)
    }

    pub fn insert_asset(&self, row: &MediaAssetRow) -> Result<(), String> {
        let conn = self.lock();
        conn
            .execute(
                "INSERT INTO media_assets (id,filename,mime,bytes,sha256,source,created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![row.id, row.filename, row.mime, row.bytes, row.sha256, row.source, row.created_at],
            )
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn get_asset(&self, id: &str) -> Result<Option<MediaAssetRow>, String> {
        let conn = self.lock();
        conn
            .query_row(
                "SELECT id,filename,mime,bytes,sha256,source,created_at FROM media_assets WHERE id=?1",
                params![id],
                |r| {
                    Ok(MediaAssetRow {
                        id: r.get(0)?,
                        filename: r.get(1)?,
                        mime: r.get(2)?,
                        bytes: r.get(3)?,
                        sha256: r.get(4)?,
                        source: r.get(5)?,
                        created_at: r.get(6)?,
                    })
                },
            )
            .optional()
            .map_err(|e| e.to_string())
    }
}
