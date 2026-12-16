import type { LogRow, RequestRow, ServiceSnapshot, StatsTotals } from './types';

export interface TailscaleStatus {
  installed: boolean;
  running: boolean;
  logged_in: boolean;
  dns_name: string | null;
  ipv4: string | null;
  version: string | null;
  detail: string | null;
}

export interface StrataProbe {
  available: boolean;
  version: string | null;
  detail: string | null;
}

export interface VersionInfo {
  current: string | null;
  latest: string | null;
  update_available: boolean;
}

export interface UpdatesInfo {
  strata: VersionInfo;
  tailscale: VersionInfo;
}

export interface ConnectInfo {
  base_url: string;
  root_url: string;
  remote_base_url: string | null;
  remote_root_url: string | null;
  api_key_required: boolean;
  model: string;
  env: string;
  curl: string;
}

export interface AppConfig {
  local_port: number;
  remote_ingress_port: number;
  serve_port: number;
  upstream_url: string;
  internal_api_key: string | null;
  model_name: string;
  model_path: string;
  strata_bin: string;
  strata_args: string[];
  remote_enabled: boolean;
  api_key_required: boolean;
  language: string;
  startup_timeout_secs: number;
  tailscale_bin: string;
  autostart_app: boolean;
  autostart_service: boolean;
}

export interface ActionResponse {
  ok: boolean;
  error?: string;
  data?: ServiceSnapshot;
}

async function request<T>(path: string, init?: RequestInit): Promise<T> {
  const res = await fetch(path, {
    headers: { 'content-type': 'application/json' },
    ...init,
  });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return (await res.json()) as T;
}

export async function fetchSnapshot(): Promise<ServiceSnapshot | null> {
  try {
    return await request<ServiceSnapshot>('/api/snapshot');
  } catch {
    return null;
  }
}

export async function postAction(path: string, body?: unknown): Promise<ActionResponse> {
  try {
    return await request<ActionResponse>(path, {
      method: 'POST',
      body: body === undefined ? '{}' : JSON.stringify(body),
    });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function fetchStats(range: string): Promise<StatsTotals | null> {
  try {
    const res = await request<{ ok: boolean; data?: StatsTotals }>(`/api/stats?range=${encodeURIComponent(range)}`);
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export async function fetchRequests(limit = 100): Promise<RequestRow[]> {
  try {
    const res = await request<{ ok: boolean; data?: RequestRow[] }>(`/api/requests?limit=${limit}`);
    return res.ok && res.data ? res.data : [];
  } catch {
    return [];
  }
}

export async function fetchLogs(limit = 150): Promise<LogRow[]> {
  try {
    const res = await request<{ ok: boolean; data?: LogRow[] }>(`/api/logs?limit=${limit}`);
    return res.ok && res.data ? res.data : [];
  } catch {
    return [];
  }
}

export async function fetchTailscale(): Promise<TailscaleStatus | null> {
  try {
    const res = await request<{ ok: boolean; data?: TailscaleStatus }>('/api/tailscale');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export interface InstallResult<T> {
  ok: boolean;
  error?: string;
  data?: T;
  message?: string;
  started?: boolean;
}

export async function installTailscale(): Promise<InstallResult<TailscaleStatus>> {
  try {
    return await request<InstallResult<TailscaleStatus>>('/api/tailscale/install', { method: 'POST', body: '{}' });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function installStrata(): Promise<InstallResult<StrataProbe>> {
  try {
    return await request<InstallResult<StrataProbe>>('/api/strata/install', { method: 'POST', body: '{}' });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function fetchStrata(): Promise<StrataProbe | null> {
  try {
    const res = await request<{ ok: boolean; data?: StrataProbe }>('/api/strata');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export async function fetchUpdates(): Promise<UpdatesInfo | null> {
  try {
    const res = await request<{ ok: boolean; data?: UpdatesInfo }>('/api/updates');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export async function fetchConnect(): Promise<ConnectInfo | null> {
  try {
    const res = await request<{ ok: boolean; data?: ConnectInfo }>('/api/connect');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export async function fetchConfig(): Promise<AppConfig | null> {
  try {
    return await request<AppConfig>('/api/config');
  } catch {
    return null;
  }
}

export async function saveConfig(cfg: AppConfig): Promise<ActionResponse> {
  try {
    return await request<ActionResponse>('/api/config', { method: 'PUT', body: JSON.stringify(cfg) });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function setAutostart(enabled: boolean): Promise<ActionResponse> {
  return postAction('/api/autostart', { enabled });
}

export async function rotateApiKey(): Promise<{ ok: boolean; key?: string; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: { key: string }; error?: string }>('/api/apikey', {
      method: 'POST',
      body: JSON.stringify({ action: 'rotate' }),
    });
    return { ok: res.ok, key: res.data?.key, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function showApiKey(): Promise<string | null> {
  try {
    const res = await request<{ ok: boolean; data?: { key: string | null } }>('/api/apikey', {
      method: 'POST',
      body: JSON.stringify({ action: 'show' }),
    });
    return res.ok ? res.data?.key ?? null : null;
  } catch {
    return null;
  }
}
