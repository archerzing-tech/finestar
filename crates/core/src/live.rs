use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const WINDOW_SECS: u64 = 60;

#[derive(Default)]
struct Inner {
    events: VecDeque<(Instant, u32)>,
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
        while let Some((at, _)) = inner.events.front() {
            if cutoff.is_some_and(|c| *at < c) {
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

    pub fn request_finished(&self, completion_tokens: u32, ttft_ms: Option<f64>) {
        let now = Instant::now();
        let mut g = self.inner.lock().unwrap();
        g.active_streams = (g.active_streams - 1).max(0);
        g.events.push_back((now, completion_tokens));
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
        let mut buckets = [0u32; WINDOW_SECS as usize];
        let mut total_tokens = 0u32;
        let mut count = 0u32;
        for (at, tokens) in g.events.iter() {
            let elapsed = now.duration_since(*at).as_secs();
            if elapsed < WINDOW_SECS {
                let idx = (WINDOW_SECS - 1 - elapsed) as usize;
                buckets[idx] += *tokens;
                total_tokens += *tokens;
                count += 1;
            }
        }
        let has_events = count > 0;
        let decode_tps = if has_events {
            Some(total_tokens as f64 / WINDOW_SECS as f64)
        } else {
            None
        };
        let request_rate = if has_events {
            Some(count as f64 / WINDOW_SECS as f64)
        } else {
            None
        };
        let spark: Vec<f64> = if has_events {
            buckets.iter().map(|b| *b as f64).collect()
        } else {
            Vec::new()
        };
        let peak = if has_events {
            Some(spark.iter().cloned().fold(f64::MIN, f64::max))
        } else {
            None
        };
        let avg = if has_events {
            Some(spark.iter().sum::<f64>() / spark.len() as f64)
        } else {
            None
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
        live.request_finished(30, Some(700.0));
        let snap = live.snapshot();
        assert_eq!(snap.active_streams, Some(0));
        assert!((snap.decode_tps.unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(snap.ttft_ms, Some(700.0));
        assert_eq!(snap.spark.len(), 60);
        assert_eq!(snap.spark.last(), Some(&30.0));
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
