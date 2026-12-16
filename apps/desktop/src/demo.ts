import type { LiveMetrics, RequestRow, ServiceSnapshot } from './types';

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
    version: '0.1.0',
    model_name: mode === 'first' ? 'qwen3.8-coder-7b' : 'qwen3.8-flash-next',
    model_path: mode === 'first' ? null : '/Users/studio/models/qwen3.8-flash-next.gguf',
    uptime_seconds: mode === 'running' ? 4 * 3600 + 33 * 60 : null,
    local_base_url: 'http://127.0.0.1:18400/v1',
    remote_base_url: mode === 'running' ? 'https://studio-mac.otter-mesh.ts.net:8443/v1' : null,
    remote: {
      enabled: mode === 'running',
      state: mode === 'running' ? 'on' : mode === 'stopped' ? 'paused' : 'off',
      detail: mode === 'running' ? 'Serve · 8443' : null,
    },
    api_key_required: false,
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
