export type Lang = 'zh' | 'en';

export type Domain = 'lang' | 'view';

export type ServiceState =
  | 'unprepared'
  | 'preparing'
  | 'starting'
  | 'loading_model'
  | 'available'
  | 'stopping'
  | 'stopped'
  | 'unavailable';

export type Page = 'overview' | 'board' | 'models' | 'remote' | 'connect' | 'activity' | 'settings';

export interface RequestRow {
  at: string;
  source: 'local' | 'tailnet' | 'public';
  endpoint: string;
  status: number;
  duration_ms: number | null;
  ttft_ms: number | null;
  prompt_tokens: number | null;
  completion_tokens: number | null;
  estimated: boolean;
  request_id: string;
}

export interface LogRow {
  ts: string;
  level: 'INFO' | 'WARN' | 'ERROR' | 'DEBUG';
  component: string;
  event: string;
  message: string;
  request_id?: string | null;
}

export interface LiveMetrics {
  decode_tps: number | null;
  request_rate: number | null;
  slots_in_use: number | null;
  slots_max: number | null;
  active_streams: number | null;
  ttft_ms: number | null;
  queue_length: number | null;
  spark: number[];
  peak: number | null;
  avg: number | null;
}

export interface LanFirewall {
  profile: string | null;
  firewall: boolean;
  blocked: boolean;
  allowed: boolean;
  command: string | null;
}

export interface Resources {
  gpu_pct: number | null;
  memory_used_gb: number | null;
  memory_total_gb: number | null;
  context_tokens: number | null;
  context_max: number | null;
}

export interface ServiceSnapshot {
  state: ServiceState;
  host_name: string;
  platform: string;
  version: string;
  model_name: string;
  model_path: string | null;
  uptime_seconds: number | null;
  local_base_url: string;
  lan_base_url: string | null;
  lan_base_url_v6: string | null;
  remote_base_url: string | null;
  remote: {
    enabled: boolean;
    state: 'off' | 'on' | 'paused' | 'unavailable';
    mode?: 'serve' | 'direct' | 'public' | null;
    detail: string | null;
    fallback_reason?: string | null;
  };
  lan_firewall?: LanFirewall | null;
  api_key_required: boolean;
  api_key_preview?: string | null;
  autostart_app: boolean;
  autostart_service: boolean;
  public_enabled: boolean;
  live: LiveMetrics | null;
  resources: Resources | null;
  recent_requests: RequestRow[];
  logs: LogRow[];
  error: string | null;
  start_elapsed_secs?: number | null;
  start_message?: string | null;
  gpu?: {
    mode: string;
    llm_device: number;
    media_device: number;
    leases: { owner: 'llm' | 'media'; device: number; pid?: number | null; label: string; acquired_at: number }[];
    gpus: { index: number; name: string; vram_total_mb: number; vram_used_mb: number; arch?: string | null }[];
  };
}

export interface HealthItem {
  name: string;
  ok: boolean | null;
  detail: string;
}

export interface StatsTotals {
  requests: number;
  success: number;
  errors: number;
  prompt_tokens: number;
  completion_tokens: number;
  estimated_ratio: number | null;
  sessions: number;
  decode_tps: number | null;
  ttft_p50_ms: number | null;
  ttft_p95_ms: number | null;
  availability: number | null;
  local_requests: number;
  tailnet_requests: number;
  public_requests: number;
  hourly: { hour: string; local: number; tailnet: number; public: number }[];
  endpoints: { endpoint: string; count: number }[];
  top_errors: { status: number; endpoint: string; count: number }[];
  health: HealthItem[];
  range: string;
  generated_at: string;
}
