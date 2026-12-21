export interface MediaLease {
  owner: 'llm' | 'media';
  device: number;
  pid?: number | null;
  label: string;
  acquired_at: number;
}

export interface MediaGpuInfo {
  index: number;
  name: string;
  vram_total_mb: number;
  vram_used_mb: number;
  arch?: string | null;
}

export interface MediaEngineProbe {
  available: boolean;
  path?: string | null;
  version?: string | null;
  detail?: string | null;
}

export interface MediaSettings {
  tela_bin: string;
  models_dir: string;
  output_dir: string;
  gpu_mode: string;
  gpu_device?: number | null;
  llm_device?: number | null;
  auto_yield: boolean;
  ffmpeg_dir: string;
  vram_budget_gb?: number | null;
  setup_done: boolean;
  remote_max_queued: number;
  remote_priority: number;
  upload_max_mb: number;
}

export interface MediaReadiness {
  platform_ok: boolean;
  env_ok: boolean;
  env_detail: string;
  engine_ready: boolean;
  engine_detail: string;
  engine_latest_version: string;
  engine_update_available: boolean;
  ffmpeg_ready: boolean;
  ffmpeg_detail: string;
  models_ready: boolean;
  installed_models: number;
  total_models: number;
  recommended_bundle: string;
  ready_bundles: string[];
  ready: boolean;
}

export interface MediaEngineSetup {
  state: string;
  version: string;
  downloaded_bytes: number;
  total_bytes: number;
  message?: string | null;
}

export interface MediaModelDownloadView {
  active: boolean;
  queued: number;
  model_id?: string | null;
  display_name?: string | null;
  state?: string | null;
  downloaded_bytes: number;
  total_bytes: number;
  error?: string | null;
}

export interface MediaBundleStatus {
  id: string;
  display_name: string;
  description: string;
  purpose: string;
  min_vram_gb: number;
  recommended: boolean;
  model_ids: string[];
  installed_count: number;
  total_count: number;
  total_bytes: number;
  missing_bytes: number;
  ready: boolean;
}

export interface MediaModelView {
  id: string;
  display_name: string;
  role: string;
  filename: string;
  subdir: string;
  repo: string;
  revision: string;
  subpath: string;
  size_bytes: number;
  sha256: string;
  precision: string;
  min_vram_gb: number;
  min_arch?: string | null;
  recommended: boolean;
  installed: boolean;
  dest_path: string;
  found_path?: string | null;
  managed?: boolean;
  job?: MediaJob | null;
}

export interface MediaCatalog {
  engine_latest_version: string;
  models_dir: string;
  bundles: MediaBundleStatus[];
  models: MediaModelView[];
}

export interface MediaSnapshot {
  platform_supported: boolean;
  platform_detail: string;
  engine: MediaEngineProbe;
  doctor_ok?: boolean | null;
  gpu: {
    mode: string;
    llm_device: number;
    media_device: number;
    leases: MediaLease[];
    gpus: MediaGpuInfo[];
  };
  settings: MediaSettings;
  models_dir: string;
  output_dir: string;
  queue_paused: boolean;
  counts: { queued: number; running: number };
  readiness: MediaReadiness;
  catalog_ready: MediaBundleStatus[];
  engine_setup: MediaEngineSetup;
  ffmpeg_setup: MediaEngineSetup;
  model_download: MediaModelDownloadView;
}

export interface MediaJob {
  id: string;
  kind: string;
  status: string;
  waiting_reason?: string | null;
  recipe_json: string;
  argv_json?: string | null;
  engine_version?: string | null;
  model_id?: string | null;
  seed?: number | null;
  progress?: number | null;
  phase?: string | null;
  exit_code?: number | null;
  error_code?: string | null;
  error_detail?: string | null;
  output_path?: string | null;
  priority: number;
  source: string;
  created_at: number;
  started_at?: number | null;
  finished_at?: number | null;
  elapsed_ms?: number | null;
}

export interface MediaOutput {
  id: string;
  job_id: string;
  kind: string;
  path: string;
  thumb_path?: string | null;
  bytes?: number | null;
  width?: number | null;
  height?: number | null;
  duration_ms?: number | null;
  starred: boolean;
  created_at: number;
}

export interface MediaIssue {
  level: string;
  code: string;
  message: string;
}

export interface MediaResult<T> {
  ok: boolean;
  code?: string;
  error?: string;
  data?: T;
}

async function call<T>(path: string, init?: RequestInit): Promise<MediaResult<T>> {
  try {
    const res = await fetch(path, {
      headers: { 'content-type': 'application/json' },
      ...init,
    });
    const json = (await res.json()) as MediaResult<T>;
    return json;
  } catch (e) {
    return { ok: false, error: String(e) };
  }
}

export async function fetchMediaSnapshot(): Promise<MediaSnapshot | null> {
  const r = await call<MediaSnapshot>('/api/media/snapshot');
  return r.ok && r.data ? r.data : null;
}

export async function fetchMediaCatalog(): Promise<MediaCatalog | null> {
  const r = await call<MediaCatalog>('/api/media/catalog');
  return r.ok && r.data ? r.data : null;
}

export async function downloadMediaBundle(bundleId: string): Promise<MediaResult<{ queued: string[] }>> {
  return call('/api/media/models/download', {
    method: 'POST',
    body: JSON.stringify({ bundle_id: bundleId }),
  });
}

export async function downloadMediaModels(modelIds: string[]): Promise<MediaResult<{ queued: string[] }>> {
  return call('/api/media/models/download', {
    method: 'POST',
    body: JSON.stringify({ model_ids: modelIds }),
  });
}

export async function installMediaEngine(): Promise<MediaResult<MediaEngineSetup>> {
  return call('/api/media/setup/engine', { method: 'POST', body: '{}' });
}

export async function installMediaFfmpeg(): Promise<MediaResult<MediaSnapshot>> {
  return call('/api/media/setup/apply', { method: 'POST', body: JSON.stringify({ step: 'ffmpeg' }) });
}

export async function installMediaAll(): Promise<MediaResult<{ started: string[] }>> {
  return call('/api/media/setup/apply', { method: 'POST', body: JSON.stringify({ step: 'all' }) });
}

export interface MediaSetupStep {
  id: string;
  state: string;
  detail: string;
  action?: string | null;
}

export async function fetchMediaSetup(): Promise<{ steps: MediaSetupStep[]; ready: boolean; setup_done: boolean } | null> {
  const r = await call<{ steps: MediaSetupStep[]; ready: boolean; setup_done: boolean }>('/api/media/setup');
  return r.ok && r.data ? r.data : null;
}

export async function deleteMediaModel(modelId: string): Promise<MediaResult<MediaSnapshot>> {
  return call('/api/media/models/delete', { method: 'POST', body: JSON.stringify({ model_id: modelId }) });
}

export async function probeEngine(): Promise<MediaEngineProbe | null> {
  const r = await call<MediaEngineProbe>('/api/media/probe', { method: 'POST', body: '{}' });
  return r.ok && r.data ? r.data : null;
}

export async function runDoctor(): Promise<{ ok: boolean; detail?: string | null; raw?: unknown } | null> {
  const r = await call<{ ok: boolean; detail?: string | null; raw?: unknown }>('/api/media/doctor', {
    method: 'POST',
    body: '{}',
  });
  return r.ok && r.data ? r.data : null;
}

export async function fetchMediaJobs(): Promise<MediaJob[]> {
  const r = await call<MediaJob[]>('/api/media/jobs?limit=100');
  return r.ok && r.data ? r.data : [];
}

export async function submitMediaJob(recipe: unknown): Promise<MediaResult<MediaJob> & { issues?: MediaIssue[] }> {
  const r = await call<MediaJob>('/api/media/jobs', {
    method: 'POST',
    body: JSON.stringify({ recipe }),
  });
  const issues = (r.data as unknown as { issues?: MediaIssue[] })?.issues;
  return { ...r, issues: issues ?? [] };
}

export async function cancelMediaJob(id: string): Promise<MediaResult<unknown>> {
  return call(`/api/media/jobs/${id}/cancel`, { method: 'POST', body: '{}' });
}

export async function retryMediaJob(id: string): Promise<MediaResult<unknown>> {
  return call(`/api/media/jobs/${id}/retry`, { method: 'POST', body: '{}' });
}

export async function fetchJobLog(id: string): Promise<string> {
  const r = await call<{ log: string }>(`/api/media/jobs/${id}/log`);
  return r.ok && r.data ? r.data.log : '';
}

export async function pauseQueue(): Promise<MediaResult<MediaSnapshot>> {
  return call('/api/media/queue/pause', { method: 'POST', body: '{}' });
}

export async function resumeQueue(): Promise<MediaResult<MediaSnapshot>> {
  return call('/api/media/queue/resume', { method: 'POST', body: '{}' });
}

export async function yieldGpu(): Promise<MediaResult<unknown>> {
  return call('/api/media/gpu/yield', { method: 'POST', body: '{}' });
}

export async function fetchOutputs(kind?: string, starred?: boolean): Promise<MediaOutput[]> {
  const params = new URLSearchParams();
  if (kind === 'video' || kind === 'image') params.set('kind', kind);
  if (starred) params.set('starred', '1');
  params.set('limit', '100');
  const r = await call<MediaOutput[]>(`/api/media/outputs?${params.toString()}`);
  return r.ok && r.data ? r.data : [];
}

export async function starOutput(id: string, starred: boolean): Promise<MediaResult<unknown>> {
  return call(`/api/media/outputs/${id}/star`, { method: 'POST', body: JSON.stringify({ starred }) });
}

export async function deleteOutput(id: string): Promise<MediaResult<unknown>> {
  return call(`/api/media/outputs/${id}/delete`, { method: 'POST', body: '{}' });
}

export async function exportOutput(id: string, dir: string): Promise<MediaResult<unknown>> {
  return call(`/api/media/outputs/${id}/export`, { method: 'POST', body: JSON.stringify({ dir }) });
}

export function outputFileUrl(id: string): string {
  return `/api/media/outputs/${id}/file`;
}
