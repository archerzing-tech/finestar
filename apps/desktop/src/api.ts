import type { LanFirewall, LogRow, RequestRow, ServiceSnapshot, StatsTotals } from './types';

export interface TailscaleStatus {
  installed: boolean;
  running: boolean;
  logged_in: boolean;
  dns_name: string | null;
  ipv4: string | null;
  version: string | null;
  detail: string | null;
  auth_url: string | null;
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

export interface AppUpdateInfo {
  current_version: string;
  latest_version: string | null;
  available: boolean;
  notes: string | null;
  asset_name: string | null;
  asset_size: number | null;
  asset_url: string | null;
  checked_at: string;
  error: string | null;
}

export async function checkAppUpdate(): Promise<AppUpdateInfo | null> {
  try {
    const res = await request<{ ok: boolean; data?: AppUpdateInfo }>('/api/app/update');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export interface AppUpdateProgress {
  phase: 'idle' | 'downloading' | 'extracting' | 'ready' | 'failed';
  downloaded: number;
  total: number | null;
  error: string | null;
}

export async function applyAppUpdate(): Promise<{ ok: boolean; error?: string }> {
  return postAction('/api/app/update/apply');
}

export async function fetchAppUpdateProgress(): Promise<AppUpdateProgress | null> {
  try {
    const res = await request<{ ok: boolean; data?: AppUpdateProgress }>('/api/app/update/progress');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export interface ConnectInfo {
  base_url: string;
  root_url: string;
  lan_base_url: string | null;
  lan_root_url: string | null;
  lan_base_url_v6: string | null;
  lan_root_url_v6: string | null;
  remote_base_url: string | null;
  remote_root_url: string | null;
  remote_mode?: 'serve' | 'direct' | null;
  remote_state?: 'off' | 'on' | 'paused' | 'unavailable';
  remote_detail?: string | null;
  remote_fallback_reason?: string | null;
  lan_firewall?: LanFirewall | null;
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
  model_profile: string;
  model_id: string;
  models_dir: string;
  engines_dir: string;
  engine: string;
  llama_bin: string;
  llama_args: string[];
  maya_bin: string;
  maya_args: string[];
  github_mirror: string;
  hf_endpoint: string;
  strata_bin: string;
  strata_args: string[];
  remote_enabled: boolean;
  api_key_required: boolean;
  language: string;
  startup_timeout_secs: number;
  tailscale_bin: string;
  tailscale_mirror: string;
  tailscale_installer: string;
  autostart_app: boolean;
  autostart_service: boolean;
  tune_before_start: boolean;
  media_tela_bin: string;
  media_models_dir: string;
  media_output_dir: string;
  media_gpu_mode: string;
  media_gpu_device: number | null;
  llm_gpu_device: number | null;
  media_auto_yield: boolean;
  media_ffmpeg_dir: string;
  media_vram_budget_gb: number | null;
  media_setup_done: boolean;
  media_remote_max_queued: number;
  media_remote_priority: number;
  media_upload_max_mb: number;
  public_enabled: boolean;
  close_behavior: string;
  log_retention_days: number;
  remote_hosts: { id: string; name: string; root_url: string }[];
  active_remote_id: string;
  download_proxy: string;
  download_concurrency: number;
  download_segments: number;
}

export interface StorageModel {
  id: string;
  name: string;
  format: string;
  quant: string | null;
  size_bytes: number;
  path: string;
  last_used: number | null;
  current: boolean;
  ready: boolean;
}

export interface StorageInfo {
  models_dir: string | null;
  data_dir: string;
  logs_dir: string;
  models_bytes: number;
  logs_bytes: number;
  data_bytes: number;
  disk_free_bytes: number | null;
  disk_total_bytes: number | null;
  models: StorageModel[];
  cleanable_files: number;
  cleanable_bytes: number;
}

export interface StorageCleanResult {
  removed_files: number;
  freed_bytes: number;
}

export interface RuntimeInfo {
  available: boolean;
  version: string | null;
  detail: string | null;
  previous_version: string | null;
  previous_saved_at: number | null;
  can_rollback: boolean;
}

export interface RemoteHost {
  id: string;
  name: string;
  root_url: string;
  has_key: boolean;
  active: boolean;
}

export interface RemoteTestResult {
  ok: boolean;
  status: number | null;
  category: string;
  detail: string | null;
  models?: { ok: boolean; status: number | null; error: string | null };
  gen?: { ok: boolean; status: number | null; ttft_ms: number | null; error: string | null };
}

export interface LocalModel {
  id: string;
  name: string;
  format: string;
  quant: string | null;
  size_bytes: number;
  path: string;
  profile: string | null;
  source: string;
  engine: string;
  ready: boolean;
  launchable: boolean;
  modified_at: number | null;
}

export interface ModelScan {
  models_dir: string | null;
  locmodel_dir: string | null;
  strata_dir: string | null;
  selected_id: string | null;
  models: LocalModel[];
}

export interface GHSpeedInfo {
  installed: boolean;
  cli: string | null;
  data_dir: string | null;
  mirrors: string[];
  hosts_pinned: boolean;
}

export interface AccelInfo {
  github_mirror_presets: string[];
  hf_endpoint_presets: string[];
  default_hf_endpoint: string;
  ghspeed: GHSpeedInfo;
  github_mirror: string;
  hf_endpoint: string;
  active_github_mirrors: string[];
}

export type DownloadState =
  | 'queued'
  | 'downloading'
  | 'paused'
  | 'verifying'
  | 'installing'
  | 'ready'
  | 'failed'
  | 'cancelled';

export interface DownloadJob {
  id: string;
  display_name: string;
  file_name: string;
  dest_path: string;
  state: DownloadState;
  total_bytes: number;
  downloaded_bytes: number;
  speed_bps: number;
  eta_secs: number | null;
  error: string | null;
  started_at: number;
  updated_at: number;
}

export interface CatalogModel {
  id: string;
  display_name: string;
  family: string;
  params: string;
  quant: string;
  file_name: string;
  repo: string;
  size_bytes: number;
  license: string;
  source_url: string;
  capabilities: string[];
  context_length: number;
  min_ram_gb: number;
  recommended_ram_gb: number;
  description: string;
  recommended: boolean;
}

export interface CatalogItem extends CatalogModel {
  installed: boolean;
  dest_path: string;
  job: DownloadJob | null;
}

export interface StrataCatalogModel {
  id: string;
  display_name: string;
  family: string;
  model: string;
  quant: string;
  size_bytes: number;
  min_vram_gb: number;
  min_ram_gb: number;
  description: string;
  recommended: boolean;
}

export interface StrataCatalogItem extends StrataCatalogModel {
  installed: boolean;
  dest_path: string;
  job: DownloadJob | null;
}

export interface CatalogView {
  models_dir: string | null;
  models: CatalogItem[];
  strata_models: StrataCatalogItem[];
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

export async function startTailscale(): Promise<{ ok: boolean; data?: TailscaleStatus; error?: string }> {
  try {
    return await request<{ ok: boolean; data?: TailscaleStatus; error?: string }>('/api/tailscale/start', {
      method: 'POST',
      body: '{}',
    });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export type InstallPhase = 'idle' | 'resolving' | 'downloading' | 'installing' | 'done' | 'failed';

export interface InstallProgress {
  component: string;
  phase: InstallPhase;
  message: string;
  url: string;
  dest: string;
  downloaded: number;
  total: number | null;
  percent: number | null;
  speed_bps: number;
  error: string | null;
  updated_at: number;
  paused: boolean;
  pausable: boolean;
}

export interface InstallProgressMap {
  tailscale: InstallProgress | null;
  strata: InstallProgress | null;
  llamacpp: InstallProgress | null;
}

export async function fetchInstallProgress(): Promise<InstallProgressMap | null> {
  try {
    const res = await request<{ ok: boolean; data?: InstallProgressMap }>('/api/install/progress');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export interface InstallStartResult {
  ok: boolean;
  error?: string;
  message?: string;
  started?: boolean;
  running?: boolean;
}

export async function openTailscaleLogin(): Promise<{ ok: boolean; opened?: boolean; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: { opened: boolean }; error?: string }>('/api/tailscale/open-login', {
      method: 'POST',
      body: '{}',
    });
    return { ok: res.ok, opened: res.data?.opened, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function installTailscale(): Promise<InstallStartResult> {
  try {
    return await request<InstallStartResult>('/api/tailscale/install', { method: 'POST', body: '{}' });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function fetchRemoteFirewall(): Promise<LanFirewall | null> {
  try {
    const res = await request<{ ok: boolean; data?: LanFirewall | null }>('/api/remote/firewall');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export async function fixRemoteFirewall(): Promise<{ ok: boolean; data?: LanFirewall | null; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: LanFirewall | null; error?: string }>('/api/remote/firewall/fix', {
      method: 'POST',
      body: '{}',
    });
    return { ok: res.ok, data: res.data ?? null, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function diagnose(): Promise<{ ok: boolean; advice?: string; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: { advice: string }; error?: string }>('/api/diagnose', {
      method: 'POST',
      body: '{}',
    });
    return { ok: res.ok, advice: res.data?.advice, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function installStrata(): Promise<InstallStartResult> {
  try {
    return await request<InstallStartResult>('/api/strata/install', { method: 'POST', body: '{}' });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export interface EngineProbe {
  engine: string;
  label: string;
  available: boolean;
  version: string | null;
  detail: string | null;
  bin: string;
}

export async function fetchEngines(): Promise<EngineProbe[] | null> {
  try {
    const res = await request<{ ok: boolean; data?: EngineProbe[] }>('/api/engines');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export async function pauseInstall(component: string): Promise<{ ok: boolean; error?: string; data?: InstallProgress }> {
  try {
    return await request<{ ok: boolean; error?: string; data?: InstallProgress }>('/api/install/pause', {
      method: 'POST',
      body: JSON.stringify({ component }),
    });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function resumeInstall(component: string): Promise<{ ok: boolean; error?: string; data?: InstallProgress }> {
  try {
    return await request<{ ok: boolean; error?: string; data?: InstallProgress }>('/api/install/resume', {
      method: 'POST',
      body: JSON.stringify({ component }),
    });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function fetchDownloads(): Promise<DownloadJob[] | null> {
  try {
    const res = await request<{ ok: boolean; data?: { jobs: DownloadJob[]; active: boolean } }>('/api/downloads');
    return res.ok && res.data ? res.data.jobs : null;
  } catch {
    return null;
  }
}

export async function installEngine(engine: string): Promise<InstallStartResult> {
  try {
    return await request<InstallStartResult>('/api/engines/install', {
      method: 'POST',
      body: JSON.stringify({ engine }),
    });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function fetchModels(): Promise<ModelScan | null> {
  try {
    const res = await request<{ ok: boolean; data?: ModelScan }>('/api/models');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export async function selectModel(id: string): Promise<ActionResponse> {
  return postAction('/api/models/select', { id });
}

export async function fetchCatalog(): Promise<CatalogView | null> {
  try {
    const res = await request<{ ok: boolean; data?: CatalogView }>('/api/models/catalog');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

async function downloadAction(path: string, id: string): Promise<{ ok: boolean; error?: string; data?: DownloadJob }> {
  try {
    return await request<{ ok: boolean; error?: string; data?: DownloadJob }>(path, {
      method: 'POST',
      body: JSON.stringify({ id }),
    });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function startDownload(id: string) {
  return downloadAction('/api/models/download', id);
}

export async function pauseDownload(id: string) {
  return downloadAction('/api/models/download/pause', id);
}

export async function cancelDownload(id: string) {
  return downloadAction('/api/models/download/cancel', id);
}

export async function pickFolder(initial?: string, title?: string): Promise<{ ok: boolean; path?: string | null; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: { path: string | null }; error?: string }>('/api/dialog/folder', {
      method: 'POST',
      body: JSON.stringify({ initial: initial ?? '', title: title ?? '' }),
    });
    return { ok: res.ok, path: res.data?.path ?? null, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function pickFile(initial?: string): Promise<{ ok: boolean; path?: string | null; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: { path: string | null }; error?: string }>('/api/dialog/file', {
      method: 'POST',
      body: JSON.stringify({ initial: initial ?? '' }),
    });
    return { ok: res.ok, path: res.data?.path ?? null, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function fetchAccel(): Promise<AccelInfo | null> {
  try {
    const res = await request<{ ok: boolean; data?: AccelInfo }>('/api/accel');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export interface ProxyTestTarget {
  id: string;
  label: string;
  ok: boolean;
  status: number | null;
  ms: number;
  error: string | null;
}

export interface ProxyTestResult {
  proxy: string;
  ok: boolean;
  passed: number;
  total: number;
  targets: ProxyTestTarget[];
}

export async function testProxy(proxy: string): Promise<{ ok: boolean; data?: ProxyTestResult; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: ProxyTestResult; error?: string }>('/api/proxy/test', {
      method: 'POST',
      body: JSON.stringify({ proxy }),
    });
    return { ok: res.ok, data: res.data, error: res.error };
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

export async function fixLanFirewall(): Promise<ActionResponse> {
  return postAction('/api/lan/firewall/fix');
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

export interface VerifyStep {
  ok: boolean;
  status: number | null;
  error: string | null;
}

export interface VerifyResult {
  models: VerifyStep;
  gen: VerifyStep & { ttft_ms: number | null };
}

export async function verifyConnection(baseUrl: string, key: string | null, model: string): Promise<VerifyResult> {
  const auth: Record<string, string> = key ? { authorization: `Bearer ${key}` } : {};
  const step = async (url: string, init?: RequestInit): Promise<VerifyStep> => {
    try {
      const res = await fetch(url, {
        ...init,
        headers: { 'content-type': 'application/json', ...auth },
      });
      if (res.ok) return { ok: true, status: res.status, error: null };
      return { ok: false, status: res.status, error: `HTTP ${res.status}` };
    } catch {
      return { ok: false, status: null, error: 'offline' };
    }
  };
  const models = await step(`${baseUrl}/models`);
  if (!models.ok) {
    return { models, gen: { ok: false, status: null, error: 'skipped', ttft_ms: null } };
  }
  const started = performance.now();
  const gen = await step(`${baseUrl}/chat/completions`, {
    method: 'POST',
    body: JSON.stringify({
      model,
      messages: [{ role: 'user', content: 'Reply with OK only.' }],
      max_tokens: 4,
      stream: false,
    }),
  });
  return { models, gen: { ...gen, ttft_ms: gen.ok ? Math.round(performance.now() - started) : null } };
}

export async function fetchStorage(): Promise<StorageInfo | null> {
  try {
    const res = await request<{ ok: boolean; data?: StorageInfo }>('/api/storage');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export async function cleanStorage(): Promise<{ ok: boolean; result?: StorageCleanResult; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: StorageCleanResult; error?: string }>('/api/storage/clean', {
      method: 'POST',
      body: '{}',
    });
    return { ok: res.ok, result: res.data, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function openStoragePath(target: 'models' | 'logs' | 'data' | 'engines'): Promise<{ ok: boolean; error?: string }> {
  return postAction('/api/storage/open', { target });
}

export async function fetchRuntimeInfo(): Promise<RuntimeInfo | null> {
  try {
    const res = await request<{ ok: boolean; data?: RuntimeInfo }>('/api/runtime');
    return res.ok && res.data ? res.data : null;
  } catch {
    return null;
  }
}

export async function rollbackRuntime(): Promise<ActionResponse & { runtime?: RuntimeInfo }> {
  try {
    return await request<ActionResponse & { runtime?: RuntimeInfo }>('/api/runtime/rollback', {
      method: 'POST',
      body: '{}',
    });
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function setPublicAccess(enabled: boolean, enableApiKey: boolean): Promise<ActionResponse> {
  return postAction('/api/public', { enabled, enable_api_key: enableApiKey });
}

export async function clearLogs(): Promise<ActionResponse> {
  return postAction('/api/logs/clear');
}

export async function fetchRemoteHosts(): Promise<RemoteHost[]> {
  try {
    const res = await request<{ ok: boolean; data?: RemoteHost[] }>('/api/remote-hosts');
    return res.ok && res.data ? res.data : [];
  } catch {
    return [];
  }
}

export async function saveRemoteHost(input: {
  id?: string;
  name: string;
  root_url: string;
  api_key?: string;
  clear_key?: boolean;
  active?: boolean;
}): Promise<{ ok: boolean; hosts?: RemoteHost[]; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: RemoteHost[]; error?: string }>('/api/remote-hosts/save', {
      method: 'POST',
      body: JSON.stringify(input),
    });
    return { ok: res.ok, hosts: res.data, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function deleteRemoteHost(id: string): Promise<{ ok: boolean; hosts?: RemoteHost[]; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: RemoteHost[]; error?: string }>('/api/remote-hosts/delete', {
      method: 'POST',
      body: JSON.stringify({ id }),
    });
    return { ok: res.ok, hosts: res.data, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function setActiveRemote(id: string): Promise<{ ok: boolean; hosts?: RemoteHost[]; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: RemoteHost[]; error?: string }>('/api/remote-hosts/active', {
      method: 'POST',
      body: JSON.stringify({ id }),
    });
    return { ok: res.ok, hosts: res.data, error: res.error };
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function testRemoteHost(id: string): Promise<{ ok: boolean; result?: RemoteTestResult; error?: string }> {
  try {
    const res = await request<{ ok: boolean; data?: RemoteTestResult; error?: string }>('/api/remote-hosts/test', {
      method: 'POST',
      body: JSON.stringify({ id }),
    });
    return { ok: res.ok, result: res.data, error: res.error };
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
