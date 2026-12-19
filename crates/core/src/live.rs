use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WINDOW_SECS: u64 = 60;
const MIN_DECODE_MS: f64 = 50.0;

#[derive(Clone, Copy)]
struct Event {
    at: Instant,
    tokens: f64,
    decode_secs: Option<f64>,
}

#[derive(Default)]
struct Inner {
    events: VecDeque<Event>,
    active_streams: i64,
    queue_length: i64,
    last_ttft_ms: Option<f64>,
    slots_in_use: Option<u32>,
    slots_max: Option<u32>,
}

pub struct LiveMetrics {
    inner: Mutex<Inner>,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default, PartialEq)]
pub struct LiveSnapshot {
    pub decode_tps: Option<f64>,
    pub request_rate: Option<f64>,
    pub slots_in_use: Option<u32>,
    pub slots_max: Option<u32>,
    pub active_streams: Option<i64>,
    pub ttft_ms: Option<f64>,
    pub queue_length: Option<i64>,
    pub spark: Vec<f64>,
    pub peak: Option<f64>,
    pub avg: Option<f64>,
}

impl Default for LiveMetrics {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveMetrics {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(Inner::default()),
        }
    }

    fn prune(inner: &mut Inner, now: Instant) {
        let cutoff = now.checked_sub(Duration::from_secs(WINDOW_SECS));
        while let Some(event) = inner.events.front() {
            if cutoff.is_some_and(|c| event.at < c) {
                inner.events.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn request_started(&self) {
        let mut g = self.inner.lock().unwrap();
        g.active_streams += 1;
    }

    /// Decrement the in-flight counter without recording a finished request
    /// (used when a request ends before reaching the metering stream).
    pub fn request_ended(&self) {
        let mut g = self.inner.lock().unwrap();
        g.active_streams = (g.active_streams - 1).max(0);
    }

    /// Record a finished inference request. `decode_ms` is the generation time
    /// (`duration_ms - ttft_ms`); it is ignored when it is too short to give a
    /// meaningful decode rate. Decode speed is aggregated token-weighted over
    /// the sliding window, so idle gaps do not dilute the reported tok/s.
    pub fn request_finished(&self, completion_tokens: u32, ttft_ms: Option<f64>, decode_ms: Option<f64>) {
        let now = Instant::now();
        let decode_secs = decode_ms
            .filter(|ms| *ms > MIN_DECODE_MS && completion_tokens > 0)
            .map(|ms| ms / 1000.0);
        let mut g = self.inner.lock().unwrap();
        g.active_streams = (g.active_streams - 1).max(0);
        g.events.push_back(Event {
            at: now,
            tokens: completion_tokens as f64,
            decode_secs,
        });
        if ttft_ms.is_some() {
            g.last_ttft_ms = ttft_ms;
        }
        Self::prune(&mut g, now);
    }

    pub fn set_queue(&self, queue: i64) {
        self.inner.lock().unwrap().queue_length = queue.max(0);
    }

    pub fn set_slots(&self, used: Option<u32>, max: Option<u32>) {
        let mut g = self.inner.lock().unwrap();
        g.slots_in_use = used;
        g.slots_max = max;
    }

    pub fn reset(&self) {
        let mut g = self.inner.lock().unwrap();
        *g = Inner::default();
    }

    pub fn snapshot(&self) -> LiveSnapshot {
        let now = Instant::now();
        let mut g = self.inner.lock().unwrap();
        Self::prune(&mut g, now);
        let mut buckets = [0.0f64; WINDOW_SECS as usize];
        let mut count = 0u32;
        let mut total_tokens = 0.0f64;
        let mut total_decode_secs = 0.0f64;
        let mut has_decode = false;
        for event in g.events.iter() {
            count += 1;
            let Some(decode_secs) = event.decode_secs else {
                continue;
            };
            if decode_secs <= 0.0 || event.tokens <= 0.0 {
                continue;
            }
            has_decode = true;
            total_tokens += event.tokens;
            total_decode_secs += decode_secs;
            // Spread the request's tokens over its decode interval so each
            // one-second bucket holds the tok/s observed in that second.
            let start = event
                .at
                .checked_sub(Duration::from_secs_f64(decode_secs))
                .or_else(|| now.checked_sub(Duration::from_secs(WINDOW_SECS)))
                .unwrap_or(event.at);
            let end = event.at;
            for (idx, bucket) in buckets.iter_mut().enumerate() {
                let Some(b_start) = now.checked_sub(Duration::from_secs(WINDOW_SECS - idx as u64)) else {
                    continue;
                };
                let Some(b_end) = now.checked_sub(Duration::from_secs(WINDOW_SECS - 1 - idx as u64)) else {
                    continue;
                };
                let lo = if start > b_start { start } else { b_start };
                let hi = if end < b_end { end } else { b_end };
                if hi > lo {
                    let overlap = hi.duration_since(lo).as_secs_f64();
                    *bucket += event.tokens * (overlap / decode_secs);
                }
            }
        }
        let decode_tps = if has_decode && total_decode_secs > 0.0 {
            Some(total_tokens / total_decode_secs)
        } else {
            None
        };
        let request_rate = if count > 0 {
            Some(count as f64 / WINDOW_SECS as f64)
        } else {
            None
        };
        let (spark, peak, avg) = if has_decode {
            let spark: Vec<f64> = buckets.to_vec();
            let peak = spark.iter().cloned().fold(f64::MIN, f64::max);
            let avg = spark.iter().sum::<f64>() / spark.len() as f64;
            (spark, Some(peak), Some(avg))
        } else {
            (Vec::new(), None, None)
        };
        LiveSnapshot {
            decode_tps,
            request_rate,
            slots_in_use: g.slots_in_use,
            slots_max: g.slots_max,
            active_streams: Some(g.active_streams),
            ttft_ms: g.last_ttft_ms,
            queue_length: Some(g.queue_length),
            spark,
            peak,
            avg,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_snapshot_has_no_numbers() {
        let live = LiveMetrics::new();
        let snap = live.snapshot();
        assert_eq!(snap.decode_tps, None);
        assert_eq!(snap.request_rate, None);
        assert!(snap.spark.is_empty());
        assert_eq!(snap.peak, None);
        assert_eq!(snap.active_streams, Some(0));
    }

    #[test]
    fn tracks_active_streams_and_finished_tokens() {
        let live = LiveMetrics::new();
        live.request_started();
        assert_eq!(live.snapshot().active_streams, Some(1));
        // 30 tokens in 100 ms of decode time => 300 tok/s, all inside the last bucket.
        live.request_finished(30, Some(700.0), Some(100.0));
        let snap = live.snapshot();
        assert_eq!(snap.active_streams, Some(0));
        assert!((snap.decode_tps.unwrap() - 300.0).abs() < 1e-6);
        assert_eq!(snap.ttft_ms, Some(700.0));
        assert_eq!(snap.spark.len(), 60);
        assert!((snap.spark.last().unwrap() - 30.0).abs() < 1e-6);
    }

    #[test]
    fn decode_tps_is_token_weighted() {
        let live = LiveMetrics::new();
        // 10 tokens over 0.5s (20 tok/s) + 90 tokens over 1.5s (60 tok/s).
        // Token-weighted aggregate = 100 / 2.0 = 50 tok/s (arithmetic mean would be 40).
        live.request_finished(10, Some(100.0), Some(500.0));
        live.request_finished(90, Some(100.0), Some(1500.0));
        let snap = live.snapshot();
        assert!((snap.decode_tps.unwrap() - 50.0).abs() < 1e-6);
    }

    #[test]
    fn ignores_samples_without_decode_time() {
        let live = LiveMetrics::new();
        live.request_started();
        live.request_finished(0, Some(50.0), None);
        let snap = live.snapshot();
        assert_eq!(snap.decode_tps, None);
        assert!(snap.spark.is_empty());
        assert_eq!(snap.peak, None);
        assert_eq!(snap.avg, None);
        assert!(snap.request_rate.is_some());
        assert_eq!(snap.active_streams, Some(0));
    }

    #[test]
    fn set_slots_and_queue() {
        let live = LiveMetrics::new();
        live.set_slots(Some(1), Some(4));
        live.set_queue(2);
        let snap = live.snapshot();
        assert_eq!(snap.slots_in_use, Some(1));
        assert_eq!(snap.slots_max, Some(4));
        assert_eq!(snap.queue_length, Some(2));
    }
}
