use chrono::{DateTime, Datelike, Duration, Local, TimeZone, Timelike};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RequestEvent {
    pub request_id: String,
    pub started_at_ms: i64,
    pub ended_at_ms: i64,
    pub source: String,
    pub endpoint: String,
    pub model: Option<String>,
    pub http_status: i64,
    pub outcome: String,
    pub stream: bool,
    pub bytes_in: i64,
    pub bytes_out: i64,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub token_source: Option<String>,
    pub ttft_ms: Option<f64>,
    pub duration_ms: f64,
    pub decode_tps: Option<f64>,
    pub client_fp: Option<String>,
    pub error_class: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HealthSample {
    pub ts_ms: i64,
    pub gateway_ok: bool,
    pub strata_ok: bool,
    pub model_loaded: bool,
    pub probe_ok: bool,
    pub probe_latency_ms: Option<f64>,
    pub remote_entry_ok: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RequestRow {
    pub at: String,
    pub source: String,
    pub endpoint: String,
    pub status: i64,
    pub duration_ms: Option<f64>,
    pub ttft_ms: Option<f64>,
    pub prompt_tokens: Option<i64>,
    pub completion_tokens: Option<i64>,
    pub estimated: bool,
    pub request_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Bucket {
    pub hour: String,
    pub local: i64,
    pub tailnet: i64,
    pub public: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct EndpointCount {
    pub endpoint: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ErrorCount {
    pub status: i64,
    pub endpoint: String,
    pub count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct HealthItem {
    pub name: String,
    pub ok: Option<bool>,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct StatsTotals {
    pub requests: i64,
    pub success: i64,
    pub errors: i64,
    pub prompt_tokens: i64,
    pub completion_tokens: i64,
    pub estimated_ratio: Option<f64>,
    pub sessions: i64,
    pub decode_tps: Option<f64>,
    pub ttft_p50_ms: Option<f64>,
    pub ttft_p95_ms: Option<f64>,
    pub availability: Option<f64>,
    pub local_requests: i64,
    pub tailnet_requests: i64,
    pub public_requests: i64,
    pub hourly: Vec<Bucket>,
    pub endpoints: Vec<EndpointCount>,
    pub top_errors: Vec<ErrorCount>,
    pub health: Vec<HealthItem>,
    pub range: String,
    pub generated_at: String,
}

const SCHEMA: &str = r#"
PRAGMA journal_mode=WAL;
CREATE TABLE IF NOT EXISTS request_events (
  request_id TEXT PRIMARY KEY,
  started_at_ms INTEGER NOT NULL,
  ended_at_ms INTEGER NOT NULL,
  source TEXT NOT NULL,
  endpoint TEXT NOT NULL,
  model TEXT,
  http_status INTEGER NOT NULL,
  outcome TEXT NOT NULL,
  stream INTEGER NOT NULL,
  bytes_in INTEGER NOT NULL,
  bytes_out INTEGER NOT NULL,
  prompt_tokens INTEGER,
  completion_tokens INTEGER,
  token_source TEXT,
  ttft_ms REAL,
  duration_ms REAL NOT NULL,
  decode_tps REAL,
  client_fp TEXT,
  error_class TEXT
);
CREATE INDEX IF NOT EXISTS idx_request_events_started ON request_events(started_at_ms);
CREATE TABLE IF NOT EXISTS health_samples (
  ts_ms INTEGER PRIMARY KEY,
  gateway_ok INTEGER NOT NULL,
  strata_ok INTEGER NOT NULL,
  model_loaded INTEGER NOT NULL,
  probe_ok INTEGER NOT NULL,
  probe_latency_ms REAL,
  remote_entry_ok INTEGER NOT NULL,
  note TEXT
);
"#;

pub fn open_db(path: &Path) -> rusqlite::Result<Connection> {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let conn = Connection::open(path)?;
    conn.execute_batch(SCHEMA)?;
    Ok(conn)
}

fn insert_event(conn: &Connection, ev: &RequestEvent) -> rusqlite::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO request_events (
          request_id, started_at_ms, ended_at_ms, source, endpoint, model, http_status,
          outcome, stream, bytes_in, bytes_out, prompt_tokens, completion_tokens, token_source,
          ttft_ms, duration_ms, decode_tps, client_fp, error_class)
         VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19)",
        params![
            ev.request_id,
            ev.started_at_ms,
            ev.ended_at_ms,
            ev.source,
            ev.endpoint,
            ev.model,
            ev.http_status,
            ev.outcome,
            ev.stream as i64,
            ev.bytes_in,
            ev.bytes_out,
            ev.prompt_tokens,
            ev.completion_tokens,
            ev.token_source,
            ev.ttft_ms,
            ev.duration_ms,
            ev.decode_tps,
            ev.client_fp,
            ev.error_class
        ],
    )?;
    Ok(())
}

#[derive(Clone)]
pub struct TelemetryHandle {
    tx: SyncSender<RequestEvent>,
}

impl TelemetryHandle {
    pub fn from_sender(tx: SyncSender<RequestEvent>) -> Self {
        Self { tx }
    }

    pub fn record(&self, ev: RequestEvent) -> bool {
        self.tx.try_send(ev).is_ok()
    }
}

#[derive(Clone)]
pub struct TelemetryStore {
    pub path: PathBuf,
}

pub fn start_writer(path: &Path) -> rusqlite::Result<(TelemetryStore, TelemetryHandle)> {
    open_db(path)?;
    let (tx, rx) = sync_channel(4096);
    let writer_path = path.to_path_buf();
    std::thread::Builder::new()
        .name("finestar-telemetry".into())
        .spawn(move || writer_loop(writer_path, rx))
        .expect("spawn telemetry writer");
    Ok((TelemetryStore { path: path.to_path_buf() }, TelemetryHandle { tx }))
}

/// Events and health samples are kept for 14 days by default.
static RETENTION_DAYS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(14);

pub fn set_retention_days(days: u32) {
    RETENTION_DAYS.store(days.clamp(1, 90), std::sync::atomic::Ordering::Relaxed);
}

pub fn prune_before(conn: &Connection, cutoff_ms: i64) -> rusqlite::Result<usize> {
    let events = conn.execute(
        "DELETE FROM request_events WHERE started_at_ms < ?1",
        params![cutoff_ms],
    )?;
    let samples = conn.execute(
        "DELETE FROM health_samples WHERE ts_ms < ?1",
        params![cutoff_ms],
    )?;
    Ok(events + samples)
}

fn retention_cutoff_ms() -> i64 {
    let days = RETENTION_DAYS.load(std::sync::atomic::Ordering::Relaxed) as i64;
    chrono::Utc::now().timestamp_millis() - days * 86_400_000
}

fn writer_loop(path: PathBuf, rx: Receiver<RequestEvent>) {
    let Ok(mut conn) = open_db(&path) else { return };
    let _ = prune_before(&conn, retention_cutoff_ms());
    let mut last_prune = std::time::Instant::now();
    while let Ok(first) = rx.recv() {
        let mut batch = vec![first];
        while batch.len() < 100 {
            match rx.try_recv() {
                Ok(ev) => batch.push(ev),
                Err(_) => break,
            }
        }
        if let Ok(tx) = conn.transaction() {
            for ev in &batch {
                let _ = insert_event(&tx, ev);
            }
            let _ = tx.commit();
        }
        if last_prune.elapsed() >= std::time::Duration::from_secs(1800) {
            let _ = prune_before(&conn, retention_cutoff_ms());
            last_prune = std::time::Instant::now();
        }
    }
}

impl TelemetryStore {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        open_db(path)?;
        Ok(Self { path: path.to_path_buf() })
    }

    pub fn insert(&self, ev: &RequestEvent) -> rusqlite::Result<()> {
        let conn = open_db(&self.path)?;
        insert_event(&conn, ev)
    }

    pub fn clear(&self) -> rusqlite::Result<()> {
        let conn = open_db(&self.path)?;
        conn.execute("DELETE FROM request_events", [])?;
        conn.execute("DELETE FROM health_samples", [])?;
        Ok(())
    }

    pub fn record_health(&self, sample: &HealthSample) -> rusqlite::Result<()> {
        let conn = open_db(&self.path)?;
        conn.execute(
            "INSERT OR REPLACE INTO health_samples
             (ts_ms, gateway_ok, strata_ok, model_loaded, probe_ok, probe_latency_ms, remote_entry_ok, note)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                sample.ts_ms,
                sample.gateway_ok as i64,
                sample.strata_ok as i64,
                sample.model_loaded as i64,
                sample.probe_ok as i64,
                sample.probe_latency_ms,
                sample.remote_entry_ok as i64,
                sample.note
            ],
        )?;
        Ok(())
    }

    pub fn recent_requests(&self, limit: usize) -> rusqlite::Result<Vec<RequestRow>> {
        let conn = open_db(&self.path)?;
        let mut stmt = conn.prepare(
            "SELECT started_at_ms, source, endpoint, http_status, duration_ms, ttft_ms,
                    prompt_tokens, completion_tokens, token_source, request_id
             FROM request_events ORDER BY started_at_ms DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            let started_ms: i64 = row.get(0)?;
            let at = Local
                .timestamp_millis_opt(started_ms)
                .single()
                .map(|d| d.format("%H:%M:%S").to_string())
                .unwrap_or_else(|| "--:--:--".into());
            let token_source: Option<String> = row.get(8)?;
            Ok(RequestRow {
                at,
                source: row.get(1)?,
                endpoint: row.get(2)?,
                status: row.get(3)?,
                duration_ms: row.get(4)?,
                ttft_ms: row.get(5)?,
                prompt_tokens: row.get(6)?,
                completion_tokens: row.get(7)?,
                estimated: token_source.as_deref() == Some("estimated"),
                request_id: row.get(9)?,
            })
        })?;
        rows.collect()
    }

    pub fn stats(&self, range: &str) -> rusqlite::Result<StatsTotals> {
        let now = Local::now();
        let (start, _buckets) = range_window(range, now);
        let conn = open_db(&self.path)?;
        let mut stmt = conn.prepare(
            "SELECT started_at_ms, source, endpoint, http_status, outcome, prompt_tokens,
                    completion_tokens, token_source, ttft_ms, duration_ms, client_fp
             FROM request_events WHERE started_at_ms >= ?1 ORDER BY started_at_ms ASC",
        )?;
        struct Row {
            started_ms: i64,
            source: String,
            endpoint: String,
            status: i64,
            outcome: String,
            prompt: Option<i64>,
            completion: Option<i64>,
            token_source: Option<String>,
            ttft_ms: Option<f64>,
            duration_ms: f64,
            client_fp: Option<String>,
        }
        let rows: Vec<Row> = stmt
            .query_map(params![start.timestamp_millis()], |row| {
                Ok(Row {
                    started_ms: row.get(0)?,
                    source: row.get(1)?,
                    endpoint: row.get(2)?,
                    status: row.get(3)?,
                    outcome: row.get(4)?,
                    prompt: row.get(5)?,
                    completion: row.get(6)?,
                    token_source: row.get(7)?,
                    ttft_ms: row.get(8)?,
                    duration_ms: row.get(9)?,
                    client_fp: row.get(10)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;

        let mut requests = 0i64;
        let mut success = 0i64;
        let mut errors = 0i64;
        let mut prompt_tokens = 0i64;
        let mut completion_tokens = 0i64;
        let mut estimated_events = 0i64;
        let mut token_events = 0i64;
        let mut ttfts: Vec<f64> = Vec::new();
        let mut weighted_tokens = 0f64;
        let mut weighted_seconds = 0f64;
        let mut local_requests = 0i64;
        let mut tailnet_requests = 0i64;
        let mut public_requests = 0i64;
        let mut endpoint_map: std::collections::BTreeMap<String, i64> = Default::default();
        let mut error_map: std::collections::BTreeMap<(i64, String), i64> = Default::default();
        let mut sessions: i64 = 0;
        let mut last_session: std::collections::HashMap<(String, String), i64> = Default::default();

        let bucket_keys: Vec<(String, String)> = build_bucket_keys(range, now);
        let mut bucket_map: std::collections::HashMap<String, Bucket> = bucket_keys
            .iter()
            .map(|(key, label)| {
                (
                    key.clone(),
                    Bucket { hour: label.clone(), local: 0, tailnet: 0, public: 0 },
                )
            })
            .collect();

        for r in &rows {
            requests += 1;
            match r.source.as_str() {
                "local" => local_requests += 1,
                "tailnet" => tailnet_requests += 1,
                "public" => public_requests += 1,
                _ => {}
            }
            if r.status >= 400 || r.outcome != "ok" {
                errors += 1;
                if r.status >= 400 {
                    *error_map.entry((r.status, r.endpoint.clone())).or_insert(0) += 1;
                }
            } else {
                success += 1;
            }
            *endpoint_map.entry(r.endpoint.clone()).or_insert(0) += 1;
            if let Some(p) = r.prompt {
                prompt_tokens += p;
                token_events += 1;
            }
            if let Some(c) = r.completion {
                completion_tokens += c;
                token_events += 1;
            }
            if r.token_source.as_deref() == Some("estimated") {
                estimated_events += 1;
            }
            if let Some(ttft) = r.ttft_ms {
                ttfts.push(ttft);
                if let Some(c) = r.completion {
                    let secs = (r.duration_ms - ttft) / 1000.0;
                    if secs > 0.05 {
                        weighted_tokens += c as f64;
                        weighted_seconds += secs;
                    }
                }
            }
            let key = (r.source.clone(), r.client_fp.clone().unwrap_or_else(|| "none".into()));
            let gap_ms = 30 * 60 * 1000;
            let new_session = match last_session.get(&key) {
                Some(prev) => r.started_ms - *prev > gap_ms,
                None => true,
            };
            if new_session {
                sessions += 1;
            }
            last_session.insert(key, r.started_ms);

            let bucket_key = if range == "7d" || range == "30d" {
                Local
                    .timestamp_millis_opt(r.started_ms)
                    .single()
                    .map(|d| format!("{}-{:02}-{:02}", d.year(), d.month(), d.day()))
                    .unwrap_or_default()
            } else {
                Local
                    .timestamp_millis_opt(r.started_ms)
                    .single()
                    .map(|d| format!("{}", d.format("%Y-%m-%d %H")))
                    .unwrap_or_default()
            };
            if let Some(b) = bucket_map.get_mut(&bucket_key) {
                match r.source.as_str() {
                    "local" => b.local += 1,
                    "tailnet" => b.tailnet += 1,
                    "public" => b.public += 1,
                    _ => {}
                }
            }
        }

        ttfts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let ttft_p50_ms = percentile_nearest_rank(&ttfts, 50.0);
        let ttft_p95_ms = percentile_nearest_rank(&ttfts, 95.0);
        let decode_tps = if weighted_seconds > 0.0 {
            Some(weighted_tokens / weighted_seconds)
        } else {
            None
        };
        let estimated_ratio = if token_events > 0 {
            Some(estimated_events as f64 / requests.max(1) as f64)
        } else {
            None
        };
        let hourly: Vec<Bucket> = bucket_keys
            .iter()
            .filter_map(|(key, _)| bucket_map.get(key).cloned())
            .collect();
        let mut endpoints: Vec<EndpointCount> = endpoint_map
            .into_iter()
            .map(|(endpoint, count)| EndpointCount { endpoint, count })
            .collect();
        endpoints.sort_by(|a, b| b.count.cmp(&a.count));
        let mut top_errors: Vec<ErrorCount> = error_map
            .into_iter()
            .map(|((status, endpoint), count)| ErrorCount { status, endpoint, count })
            .collect();
        top_errors.sort_by(|a, b| b.count.cmp(&a.count));
        top_errors.truncate(5);

        let health = self.health_items(&conn, start.timestamp_millis(), range)?;
        let availability = health_availability(&conn, start.timestamp_millis())?;

        Ok(StatsTotals {
            requests,
            success,
            errors,
            prompt_tokens,
            completion_tokens,
            estimated_ratio,
            sessions,
            decode_tps,
            ttft_p50_ms,
            ttft_p95_ms,
            availability,
            local_requests,
            tailnet_requests,
            public_requests,
            hourly,
            endpoints,
            top_errors,
            health,
            range: range.to_string(),
            generated_at: now.format("%Y-%m-%d %H:%M:%S").to_string(),
        })
    }

    fn health_items(&self, conn: &Connection, start_ms: i64, range: &str) -> rusqlite::Result<Vec<HealthItem>> {
        let mut stmt = conn.prepare(
            "SELECT ts_ms, gateway_ok, strata_ok, model_loaded, probe_ok, probe_latency_ms, remote_entry_ok
             FROM health_samples WHERE ts_ms >= ?1 ORDER BY ts_ms DESC LIMIT 1",
        )?;
        let latest = stmt
            .query_row(params![start_ms], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)? != 0,
                    row.get::<_, i64>(2)? != 0,
                    row.get::<_, i64>(3)? != 0,
                    row.get::<_, i64>(4)? != 0,
                    row.get::<_, Option<f64>>(5)?,
                    row.get::<_, i64>(6)? != 0,
                ))
            })
            .ok();
        let names = ["gateway", "strata", "model", "probe", "entry"];
        Ok(match latest {
            Some((ts, gw, strata, model, probe, latency, entry)) => {
                let at = Local
                    .timestamp_millis_opt(ts)
                    .single()
                    .map(|d| d.format("%H:%M:%S").to_string())
                    .unwrap_or_default();
                let probe_detail = latency
                    .map(|l| format!("{} ms · {at}", l.round() as i64))
                    .unwrap_or_else(|| at.clone());
                vec![
                    HealthItem { name: names[0].into(), ok: Some(gw), detail: at.clone() },
                    HealthItem { name: names[1].into(), ok: Some(strata), detail: at.clone() },
                    HealthItem { name: names[2].into(), ok: Some(model), detail: at.clone() },
                    HealthItem { name: names[3].into(), ok: Some(probe), detail: probe_detail },
                    HealthItem { name: names[4].into(), ok: Some(entry), detail: at },
                ]
            }
            None => names
                .iter()
                .map(|n| HealthItem { name: (*n).into(), ok: None, detail: range.to_string() })
                .collect(),
        })
    }
}

fn health_availability(conn: &Connection, start_ms: i64) -> rusqlite::Result<Option<f64>> {
    let (total, ok): (i64, i64) = conn.query_row(
        "SELECT COUNT(*), COALESCE(SUM(probe_ok), 0) FROM health_samples WHERE ts_ms >= ?1",
        params![start_ms],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    if total == 0 {
        Ok(None)
    } else {
        Ok(Some(ok as f64 / total as f64 * 100.0))
    }
}

pub fn percentile_nearest_rank(sorted: &[f64], p: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    let idx = rank.max(1).min(sorted.len()) - 1;
    Some(sorted[idx])
}

fn range_window(range: &str, now: DateTime<Local>) -> (DateTime<Local>, usize) {
    match range {
        "24h" => (now - Duration::hours(24), 24),
        "7d" => (now - Duration::days(7), 7),
        "30d" => (now - Duration::days(30), 30),
        _ => {
            let start = now
                .with_hour(0)
                .and_then(|d| d.with_minute(0))
                .and_then(|d| d.with_second(0))
                .and_then(|d| d.with_nanosecond(0))
                .unwrap_or(now - Duration::hours(24));
            (start, 24)
        }
    }
}

fn build_bucket_keys(range: &str, now: DateTime<Local>) -> Vec<(String, String)> {
    let mut out = Vec::new();
    if range == "7d" || range == "30d" {
        let days: i64 = if range == "30d" { 30 } else { 7 };
        for i in (0..days).rev() {
            let d = now - Duration::days(i);
            out.push((
                format!("{}-{:02}-{:02}", d.year(), d.month(), d.day()),
                d.format("%m-%d").to_string(),
            ));
        }
    } else {
        let hour_start = now
            .with_minute(0)
            .and_then(|d| d.with_second(0))
            .and_then(|d| d.with_nanosecond(0))
            .unwrap_or(now);
        for i in (0..24).rev() {
            let d = hour_start - Duration::hours(i);
            out.push((
                format!("{}", d.format("%Y-%m-%d %H")),
                d.format("%H:00").to_string(),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_db(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join("finestar-tests");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(format!(
            "{}-{}-{}.sqlite",
            name,
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn sample(request_id: &str, offset_min: i64, source: &str, status: i64, ttft: Option<f64>, completion: Option<i64>, prompt: Option<i64>) -> RequestEvent {
        let ms = (Local::now() - Duration::minutes(offset_min)).timestamp_millis();
        RequestEvent {
            request_id: request_id.into(),
            started_at_ms: ms,
            ended_at_ms: ms + 1000,
            source: source.into(),
            endpoint: "/v1/chat/completions".into(),
            model: Some("qwen3.8-flash-next".into()),
            http_status: status,
            outcome: if status >= 400 { "error" } else { "ok" }.into(),
            stream: false,
            bytes_in: 100,
            bytes_out: 200,
            prompt_tokens: prompt,
            completion_tokens: completion,
            token_source: completion.map(|_| "upstream".into()),
            ttft_ms: ttft,
            duration_ms: 1000.0,
            decode_tps: completion.map(|c| c as f64 / ((1000.0 - ttft.unwrap_or(200.0)) / 1000.0)),
            client_fp: Some("fp1".into()),
            error_class: None,
        }
    }

    #[test]
    fn percentile_nearest_rank_works() {
        let vals: Vec<f64> = (1..=100).map(|v| v as f64).collect();
        assert_eq!(percentile_nearest_rank(&vals, 50.0), Some(50.0));
        assert_eq!(percentile_nearest_rank(&vals, 95.0), Some(95.0));
        assert_eq!(percentile_nearest_rank(&[], 50.0), None);
        assert_eq!(percentile_nearest_rank(&[5.0], 95.0), Some(5.0));
    }

    #[test]
    fn stats_aggregates_events() {
        let path = temp_db("stats");
        let store = TelemetryStore::open(&path).unwrap();
        store
            .insert(&sample("a", 5, "local", 200, Some(400.0), Some(100), Some(50)))
            .unwrap();
        store
            .insert(&sample("b", 10, "tailnet", 200, Some(900.0), Some(200), Some(60)))
            .unwrap();
        store
            .insert(&sample("c", 15, "local", 502, Some(1200.0), None, None))
            .unwrap();
        let stats = store.stats("today").unwrap();
        assert_eq!(stats.requests, 3);
        assert_eq!(stats.success, 2);
        assert_eq!(stats.errors, 1);
        assert_eq!(stats.prompt_tokens, 110);
        assert_eq!(stats.completion_tokens, 300);
        assert_eq!(stats.local_requests, 2);
        assert_eq!(stats.tailnet_requests, 1);
        assert_eq!(stats.ttft_p50_ms, Some(900.0));
        assert_eq!(stats.ttft_p95_ms, Some(1200.0));
        assert_eq!(stats.endpoints.len(), 1);
        assert_eq!(stats.top_errors[0].status, 502);
        assert_eq!(stats.sessions, 2);
        assert_eq!(stats.hourly.len(), 24);
        assert_eq!(stats.availability, None);
        assert!(stats.decode_tps.unwrap() > 0.0);
    }

    #[test]
    fn sessions_split_after_thirty_minutes() {
        let path = temp_db("sessions");
        let store = TelemetryStore::open(&path).unwrap();
        store.insert(&sample("a", 5, "local", 200, Some(300.0), Some(10), Some(10))).unwrap();
        store.insert(&sample("b", 60, "local", 200, Some(300.0), Some(10), Some(10))).unwrap();
        let stats = store.stats("today").unwrap();
        assert_eq!(stats.sessions, 2);
    }

    #[test]
    fn health_and_availability_from_samples() {
        let path = temp_db("health");
        let store = TelemetryStore::open(&path).unwrap();
        let now = Local::now().timestamp_millis();
        for i in 0..4 {
            store
                .record_health(&HealthSample {
                    ts_ms: now - i * 1000,
                    gateway_ok: true,
                    strata_ok: true,
                    model_loaded: true,
                    probe_ok: i != 1,
                    probe_latency_ms: Some(120.0),
                    remote_entry_ok: false,
                    note: None,
                })
                .unwrap();
        }
        let stats = store.stats("today").unwrap();
        assert_eq!(stats.availability, Some(75.0));
        assert_eq!(stats.health.len(), 5);
        assert_eq!(stats.health[0].name, "gateway");
        assert_eq!(stats.health[0].ok, Some(true));
        assert_eq!(stats.health[4].ok, Some(false));
    }

    #[test]
    fn recent_requests_returns_newest_first() {
        let path = temp_db("recent");
        let store = TelemetryStore::open(&path).unwrap();
        store.insert(&sample("a", 10, "local", 200, Some(300.0), Some(10), Some(10))).unwrap();
        store.insert(&sample("b", 2, "local", 200, Some(300.0), Some(10), Some(10))).unwrap();
        let recent = store.recent_requests(5).unwrap();
        assert_eq!(recent.len(), 2);
        assert_eq!(recent[0].request_id, "b");
    }

    #[test]
    fn writer_thread_persists_events() {
        let path = temp_db("writer");
        let (store, handle) = start_writer(&path).unwrap();
        handle.record(sample("w1", 1, "local", 200, Some(200.0), Some(5), Some(5)));
        std::thread::sleep(std::time::Duration::from_millis(120));
        let recent = store.recent_requests(10).unwrap();
        assert_eq!(recent.len(), 1);
    }
}
