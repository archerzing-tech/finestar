import type { LiveMetrics, RequestRow, ServiceSnapshot, StatsTotals } from './types';

export type DemoMode = 'first' | 'stopped' | 'running';

function spark(): number[] {
  const out: number[] = [];
  for (let i = 0; i < 60; i += 1) {
    out.push(39 + 8 * Math.sin(i / 5.2) + 4 * Math.sin(i / 1.9) + 2.5 * Math.sin(i / 0.8));
  }
  return out;
}

function live(): LiveMetrics {
  return {
    decode_tps: 41.2,
    request_rate: 2.4,
    slots_in_use: 1,
    slots_max: 4,
    active_streams: 1,
    ttft_ms: 800,
    queue_length: 0,
    spark: spark(),
    peak: 58.4,
    avg: 39.7,
  };
}

const requests: RequestRow[] = [
  {
    at: '14:32:05',
    source: 'local',
    endpoint: '/v1/chat/completions',
    status: 200,
    duration_ms: 2100,
    ttft_ms: 780,
    prompt_tokens: 1200,
    completion_tokens: 860,
    estimated: false,
    request_id: '9f2c4a17',
  },
  {
    at: '14:31:58',
    source: 'tailnet',
    endpoint: '/v1/chat/completions',
    status: 502,
    duration_ms: 8400,
    ttft_ms: 1100,
    prompt_tokens: 3800,
    completion_tokens: 2400,
    estimated: true,
    request_id: '3a1d88b0',
  },
  {
    at: '14:31:40',
    source: 'local',
    endpoint: '/v1/messages',
    status: 200,
    duration_ms: 5200,
    ttft_ms: 900,
    prompt_tokens: 2100,
    completion_tokens: 1100,
    estimated: false,
    request_id: '7c05e2f1',
  },
];

export function demoSnapshot(mode: DemoMode): ServiceSnapshot {
  const base: ServiceSnapshot = {
    state: mode === 'running' ? 'available' : mode === 'stopped' ? 'stopped' : 'unprepared',
    host_name: 'studio-mac',
    platform: 'macOS 15.2 · Apple M3 Pro',
    version: '0.1.2',
    model_name: mode === 'first' ? 'qwen3.8-coder-7b' : 'qwen3.8-flash-next',
    model_path: mode === 'first' ? null : '/Users/studio/models/qwen3.8-flash-next.gguf',
    uptime_seconds: mode === 'running' ? 4 * 3600 + 33 * 60 : null,
    local_base_url: 'http://127.0.0.1:18400/v1',
    lan_base_url: 'http://192.168.1.20:18400/v1',
    lan_base_url_v6: null,
    remote_base_url: mode === 'running' ? 'https://studio-mac.otter-mesh.ts.net:8443/v1' : null,
    remote: {
      enabled: mode === 'running',
      state: mode === 'running' ? 'on' : mode === 'stopped' ? 'paused' : 'off',
      mode: mode === 'running' ? 'serve' : null,
      detail: mode === 'running' ? 'Serve · 8443' : null,
      fallback_reason: null,
    },
    lan_firewall: null,
    api_key_required: false,
    api_key_preview: null,
    autostart_app: false,
    autostart_service: false,
    public_enabled: false,
    live: mode === 'running' ? live() : null,
    resources:
      mode === 'running'
        ? { gpu_pct: 62, memory_used_gb: 6.8, memory_total_gb: 16, context_tokens: 8200, context_max: 32000 }
        : null,
    recent_requests: mode === 'first' ? [] : requests,
    logs: [
      { ts: '14:32:05', level: 'INFO', component: 'gateway', event: 'REQUEST_OK', message: '200 /v1/chat/completions' },
      { ts: '14:31:58', level: 'ERROR', component: 'strata', event: 'STRATA_STREAM_ABORTED', message: 'upstream stream interrupted' },
      { ts: '14:30:12', level: 'INFO', component: 'autostart', event: 'AUTOSTART_OK', message: 'login start complete' },
    ],
    error: null,
  };
  return base;
}

export function demoStats(range: string): StatsTotals {
  const base: Record<string, { req: number; tokIn: number; tokOut: number; ses: number; tps: number; p50: number; p95: number; up: number }> = {
    today: { req: 1284, tokIn: 2_000_000, tokOut: 400_000, ses: 37, tps: 41.2, p50: 800, p95: 1100, up: 0.998 },
    '24h': { req: 1391, tokIn: 2_100_000, tokOut: 500_000, ses: 41, tps: 40.8, p50: 820, p95: 1200, up: 0.997 },
    '7d': { req: 9420, tokIn: 14_800_000, tokOut: 3_000_000, ses: 286, tps: 39.4, p50: 900, p95: 1300, up: 0.995 },
    '30d': { req: 38140, tokIn: 58_000_000, tokOut: 13_200_000, ses: 1204, tps: 38.1, p50: 950, p95: 1400, up: 0.993 },
  };
  const b = base[range] ?? base.today;
  const dayPattern = [14, 9, 7, 5, 4, 7, 18, 30, 42, 54, 60, 66, 58, 50, 66, 78, 90, 98, 106, 112, 108, 92, 68, 42];
  let hourly: { hour: string; local: number; tailnet: number; public: number }[];
  if (range === '7d') {
    hourly = ['12-10', '12-11', '12-12', '12-13', '12-14', '12-15', '12-16'].map((h, i) => {
      const total = [1180, 1320, 1480, 1260, 1420, 1560, 1200][i];
      const local = Math.round(total * 0.62);
      return { hour: h, local, tailnet: total - local, public: 0 };
    });
  } else if (range === '30d') {
    const now = Date.now();
    hourly = Array.from({ length: 30 }, (_, i) => {
      const d = new Date(now - (29 - i) * 86400_000);
      const hour = `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
      const total = 1000 + Math.round(250 * Math.sin(i / 3) + 150 * Math.cos(i / 5)) + i * 8;
      const local = Math.round(total * 0.62);
      return { hour, local, tailnet: total - local, public: 0 };
    });
  } else {
    const scale = range === '24h' ? 1.08 : 1;
    hourly = dayPattern.map((v, i) => {
      const total = Math.round(v * scale);
      const local = Math.round(total * 0.62);
      return { hour: `${String(i).padStart(2, '0')}:00`, local, tailnet: total - local, public: 0 };
    });
  }
  const remote = Math.round(b.req * 0.38);
  const local = b.req - remote;
  return {
    requests: b.req,
    success: b.req - Math.max(0, Math.round(b.req * 0.018)),
    errors: Math.max(0, Math.round(b.req * 0.018)),
    prompt_tokens: b.tokIn,
    completion_tokens: b.tokOut,
    estimated_ratio: 0.03,
    sessions: b.ses,
    decode_tps: b.tps,
    ttft_p50_ms: b.p50,
    ttft_p95_ms: b.p95,
    availability: b.up,
    local_requests: local,
    tailnet_requests: remote,
    public_requests: 0,
    hourly,
    endpoints: [
      { endpoint: '/v1/chat/completions', count: Math.round(b.req * 0.88) },
      { endpoint: '/v1/messages', count: Math.round(b.req * 0.09) },
      { endpoint: '/v1/responses', count: Math.round(b.req * 0.03) },
    ],
    top_errors: [
      { status: 502, endpoint: '/v1/chat/completions', count: 1 },
      { status: 400, endpoint: '/v1/messages', count: 18 },
      { status: 503, endpoint: '/v1/responses', count: 4 },
    ],
    health: [
      { name: 'gateway', ok: true, detail: 'ok' },
      { name: 'strata', ok: true, detail: 'pid 4182' },
      { name: 'model', ok: true, detail: 'loaded' },
      { name: 'probe', ok: true, detail: '12 tok · 0.7s' },
      { name: 'remote_entry', ok: true, detail: 'Serve · 8443' },
    ],
    range,
    generated_at: '2026-12-16 14:32:10',
  };
}
