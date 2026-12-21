import { useCallback, useEffect, useRef, useState } from 'react';
import { fetchConfig, pickFile, pickFolder, saveConfig } from '../api';
import Select from '../Select';
import type { Lang } from '../types';
import {
  cancelMediaJob,
  deleteMediaModel,
  deleteOutput,
  downloadMediaBundle,
  downloadMediaModels,
  exportOutput,
  fetchJobLog,
  fetchMediaCatalog,
  fetchMediaJobs,
  fetchMediaSnapshot,
  fetchOutputs,
  installMediaAll,
  installMediaEngine,
  installMediaFfmpeg,
  outputFileUrl,
  pauseQueue,
  probeEngine,
  resumeQueue,
  retryMediaJob,
  runDoctor,
  starOutput,
  submitMediaJob,
  type MediaBundleStatus,
  type MediaCatalog,
  type MediaIssue,
  type MediaJob,
  type MediaOutput,
  type MediaSnapshot,
} from '../mediaApi';

type Tab = 'generate' | 'queue' | 'gallery' | 'engine';
type Kind = 'video' | 'image' | 'swap' | 'upscale';

const ROLE_LABEL: Record<string, string> = {
  image: '参考图',
  video: '参考视频',
  audio: '音频',
  first_frame: '首帧',
  last_frame: '尾帧',
};

const STATUS_LABEL: Record<string, string> = {
  queued: '排队中',
  preparing: '准备中',
  running: '运行中',
  finishing: '收尾中',
  succeeded: '已完成',
  failed: '失败',
  canceled: '已取消',
  interrupted: '已中断',
};

function statusText(job: MediaJob): string {
  if (job.status === 'queued' && job.waiting_reason === 'gpu_llm_busy') return '排队中 · 等待 LLM 让出显卡';
  if (job.status === 'queued' && job.waiting_reason === 'gpu_llm_idle') return '排队中 · LLM 占用显卡（空闲）';
  return STATUS_LABEL[job.status] ?? job.status;
}

function fmtTime(ts?: number | null): string {
  if (!ts) return '—';
  return new Date(ts * 1000).toLocaleString();
}

function fmtBytes(n?: number | null): string {
  if (!n) return '—';
  if (n > 1024 * 1024 * 1024) return `${(n / 1024 / 1024 / 1024).toFixed(2)} GB`;
  if (n > 1024 * 1024) return `${(n / 1024 / 1024).toFixed(1)} MB`;
  if (n > 1024) return `${(n / 1024).toFixed(1)} KB`;
  return `${n} B`;
}

function pickModel(catalog: MediaCatalog | null, kind: Kind): string {
  if (!catalog) return '';
  const installed = catalog.models.filter((m) => m.role === 'dit' && m.installed);
  if (installed.length === 0) return '';
  const prefer: Record<string, string[]> = {
    video: ['h3_ref2va_int8', 'h3_fl2va_int8', 'h3_ref2va_int4', 'h3_fl2va_int4'],
    image: ['h3_image_int8'],
    swap: ['viggle_swap_int4'],
    upscale: [],
  };
  for (const id of prefer[kind] ?? []) {
    const hit = installed.find((m) => m.id === id);
    if (hit) return hit.filename;
  }
  return installed[0]?.filename ?? '';
}

function fmtPct(done: number, total: number): number {
  if (!total || total <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round((done / total) * 100)));
}

const sectionStyle: React.CSSProperties = {
  border: '1px solid #2a2c2f',
  borderRadius: 8,
  padding: 14,
  marginBottom: 14,
  background: '#17181a',
};
const labelStyle: React.CSSProperties = { fontSize: 12, color: '#9aa0a6', display: 'block', marginBottom: 4 };
const inputStyle: React.CSSProperties = {
  width: '100%',
  boxSizing: 'border-box',
  background: '#101113',
  color: '#e8eaed',
  border: '1px solid #33363a',
  borderRadius: 6,
  padding: '6px 8px',
  fontSize: 13,
};
const rowStyle: React.CSSProperties = { display: 'flex', gap: 10, flexWrap: 'wrap', alignItems: 'flex-end' };
const fieldStyle: React.CSSProperties = { flex: '1 1 160px', minWidth: 140 };

export default function Studio({ lang, onToast }: { lang: Lang; onToast: (msg: string) => void }) {
  const [tab, setTab] = useState<Tab>('generate');
  const [snap, setSnap] = useState<MediaSnapshot | null>(null);
  const [jobs, setJobs] = useState<MediaJob[]>([]);
  const [outputs, setOutputs] = useState<MediaOutput[]>([]);
  const [issues, setIssues] = useState<MediaIssue[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const [detailJob, setDetailJob] = useState<MediaJob | null>(null);
  const [jobLog, setJobLog] = useState('');
  const [galleryKind, setGalleryKind] = useState<'all' | 'video' | 'image'>('all');
  const [galleryStarred, setGalleryStarred] = useState(false);
  const [catalog, setCatalog] = useState<MediaCatalog | null>(null);
  const [engineSetupMsg, setEngineSetupMsg] = useState<string | null>(null);
  const [wizardDismissed, setWizardDismissed] = useState(false);
  const [wizardSaving, setWizardSaving] = useState(false);

  const [form, setForm] = useState({
    kind: 'video' as Kind,
    prompt: '',
    model: '',
    size: '736x1312',
    frames: '73',
    seed: '42',
    steps: '',
    vram: '',
    upscaler: 'relayvsr',
  });
  const [refs, setRefs] = useState<{ path: string; role: string }[]>([]);

  const [engineForm, setEngineForm] = useState<{
    tela_bin: string;
    models_dir: string;
    ffmpeg_dir: string;
    gpu_mode: string;
    gpu_device: string;
    auto_yield: boolean;
  } | null>(null);
  const engineLoaded = useRef(false);

  const refresh = useCallback(async () => {
    const [s, j] = await Promise.all([fetchMediaSnapshot(), fetchMediaJobs()]);
    if (s) setSnap(s);
    setJobs(j);
  }, []);

  const refreshOutputs = useCallback(async () => {
    setOutputs(await fetchOutputs(galleryKind === 'all' ? undefined : galleryKind, galleryStarred));
  }, [galleryKind, galleryStarred]);

  const refreshCatalog = useCallback(async () => {
    setCatalog(await fetchMediaCatalog());
  }, []);

  useEffect(() => {
    refresh();
    const timer = window.setInterval(refresh, 1500);
    return () => window.clearInterval(timer);
  }, [refresh]);

  useEffect(() => {
    refreshOutputs();
    const timer = window.setInterval(refreshOutputs, 3000);
    return () => window.clearInterval(timer);
  }, [refreshOutputs]);

  useEffect(() => {
    refreshCatalog();
    const timer = window.setInterval(refreshCatalog, 4000);
    return () => window.clearInterval(timer);
  }, [refreshCatalog]);

  useEffect(() => {
    if (form.kind === 'upscale') return;
    const installed = (catalog?.models ?? []).filter((m) => m.role === 'dit' && m.installed);
    if (installed.length === 0) return;
    if (form.model && installed.some((m) => m.filename === form.model || m.id === form.model)) return;
    const next = pickModel(catalog, form.kind);
    if (next) setForm((prev) => ({ ...prev, model: next }));
  }, [catalog, form.kind, form.model]);

  useEffect(() => {
    if (engineLoaded.current) return;
    fetchConfig().then((cfg) => {
      if (!cfg) return;
      engineLoaded.current = true;
      setEngineForm({
        tela_bin: cfg.media_tela_bin ?? 'tela',
        models_dir: cfg.media_models_dir ?? '',
        ffmpeg_dir: cfg.media_ffmpeg_dir ?? '',
        gpu_mode: cfg.media_gpu_mode ?? 'exclusive',
        gpu_device: cfg.media_gpu_device == null ? '' : String(cfg.media_gpu_device),
        auto_yield: !!cfg.media_auto_yield,
      });
    });
  }, []);

  const addRef = async (role: string) => {
    const picked = await pickFile();
    if (!picked.ok || !picked.path) return;
    setRefs((prev) => [...prev, { path: picked.path as string, role }]);
  };

  const submit = async () => {
    if (submitting || !snap?.readiness.ready) return;
    setSubmitting(true);
    setIssues([]);
    const recipe: Record<string, unknown> = {
      schema: 1,
      kind: form.kind,
      prompt: form.kind === 'upscale' ? '' : form.prompt,
      model_id: form.kind === 'upscale' ? '' : form.model.trim(),
      refs: refs.map((r) => ({ path: r.path, role: r.role })),
      loras: [],
      knots: [],
      output: {},
      quant: {},
    };
    if (form.size.trim()) recipe.size = form.size.trim();
    if (form.frames.trim() && form.kind !== 'image') recipe.frames = Number(form.frames);
    if (form.seed.trim()) recipe.seed = Number(form.seed);
    if (form.steps.trim()) recipe.steps = Number(form.steps);
    if (form.vram.trim()) recipe.vram_budget_gb = Number(form.vram);
    if (form.kind === 'upscale') recipe.upscale = { model: form.upscaler.trim(), scale: 2 };
    const res = await submitMediaJob(recipe);
    setSubmitting(false);
    if (res.ok) {
      onToast(lang === 'zh' ? '任务已加入队列' : 'Job queued');
      setTab('queue');
      refresh();
      return;
    }
    if (res.code === 'preflight_failed') {
      const raw = (res as unknown as { data?: { issues?: MediaIssue[] } }).data?.issues ?? [];
      setIssues(raw.length ? raw : [{ level: 'error', code: 'preflight_failed', message: res.error ?? '预检未通过' }]);
      return;
    }
    setIssues([{ level: 'error', code: res.code ?? 'error', message: res.error ?? '提交失败' }]);
    onToast(res.error ?? '提交失败');
  };

  const showDetail = async (job: MediaJob) => {
    setDetailJob(job);
    setJobLog('');
    if (job.status !== 'queued' && job.status !== 'running') {
      setJobLog(await fetchJobLog(job.id));
    }
  };

  const onDoctor = async () => {
    const doc = await runDoctor();
    await probeEngine();
    await refresh();
    if (doc) onToast(doc.ok ? 'tela doctor 通过' : `tela doctor 未通过${doc.detail ? `：${doc.detail}` : ''}`);
  };

  const saveEngineForm = async () => {
    if (!engineForm) return;
    const cfg = await fetchConfig();
    if (!cfg) {
      onToast('读取配置失败');
      return;
    }
    const gpu = engineForm.gpu_device.trim();
    const next = {
      ...cfg,
      media_tela_bin: engineForm.tela_bin.trim() || 'tela',
      media_models_dir: engineForm.models_dir.trim(),
      media_ffmpeg_dir: engineForm.ffmpeg_dir.trim(),
      media_gpu_mode: engineForm.gpu_mode,
      media_gpu_device: gpu === '' ? null : Number(gpu),
      media_auto_yield: engineForm.auto_yield,
    };
    const res = await saveConfig(next);
    if (!res.ok) {
      onToast(res.error ?? '保存失败');
      return;
    }
    onToast(lang === 'zh' ? '已保存' : 'Saved');
    await probeEngine();
    await refresh();
  };

  const engine = snap?.engine;
  const leases = snap?.gpu.leases ?? [];
  const gpus = snap?.gpu.gpus ?? [];
  const readiness = snap?.readiness;
  const engineSetup = snap?.engine_setup;
  const ffmpegSetup = snap?.ffmpeg_setup;
  const modelDownload = snap?.model_download;
  const engineBusy = engineSetup?.state === 'downloading' || engineSetup?.state === 'extracting';
  const ffmpegBusy = ffmpegSetup?.state === 'downloading' || ffmpegSetup?.state === 'extracting';
  const modelBusy = !!modelDownload?.active;
  const installedModels = (catalog?.models ?? []).filter((m) => m.role === 'dit' && m.installed);

  const startEngineInstall = async () => {
    setEngineSetupMsg(null);
    const res = await installMediaEngine();
    if (!res.ok) {
      setEngineSetupMsg(res.error ?? '启动引擎下载失败');
      onToast(res.error ?? '启动引擎下载失败');
      return;
    }
    onToast(lang === 'zh' ? '已开始下载 tela 引擎' : 'Engine download started');
    refresh();
  };

  const startFfmpegInstall = async () => {
    const res = await installMediaFfmpeg();
    if (!res.ok) {
      onToast(res.error ?? '启动 FFmpeg 下载失败');
      return;
    }
    onToast(lang === 'zh' ? '已开始下载 FFmpeg' : 'FFmpeg download started');
    refresh();
  };

  const finishWizard = async () => {
    if (wizardSaving) return;
    setWizardSaving(true);
    const cfg = await fetchConfig();
    if (cfg) {
      await saveConfig({ ...cfg, media_setup_done: true });
    }
    setWizardSaving(false);
    setWizardDismissed(true);
    await refresh();
    onToast(lang === 'zh' ? '准备完成，可以开始创作' : 'Setup finished');
  };

  const startAllDownloads = async () => {
    setEngineSetupMsg(null);
    const res = await installMediaAll();
    if (!res.ok) {
      onToast(res.error ?? '启动下载失败');
      return;
    }
    const started = (res.data as { started?: string[] } | undefined)?.started ?? [];
    if (started.length === 0) {
      onToast(lang === 'zh' ? '没有需要下载的项目' : 'Nothing to download');
    } else {
      const label: Record<string, string> = { engine: 'tela 引擎', ffmpeg: 'FFmpeg', models: '模型' };
      onToast(
        lang === 'zh'
          ? `已开始一键下载：${started.map((s) => label[s] ?? s).join('、')}`
          : 'One-click download started',
      );
    }
    refresh();
    refreshCatalog();
  };

  const startModelDownload = async (modelId: string) => {
    const res = await downloadMediaModels([modelId]);
    if (!res.ok) {
      onToast(res.error ?? '启动模型下载失败');
      return;
    }
    onToast(lang === 'zh' ? '已加入模型下载队列' : 'Model download queued');
    refresh();
    refreshCatalog();
  };

  const startBundleDownload = async (bundleId: string) => {
    const res = await downloadMediaBundle(bundleId);
    if (!res.ok) {
      onToast(res.error ?? '启动模型下载失败');
      return;
    }
    onToast(lang === 'zh' ? '已加入模型下载队列，进度见上方或下载中心' : 'Model download queued');
    refresh();
    refreshCatalog();
  };

  const readyBundles: MediaBundleStatus[] = snap?.catalog_ready.filter((b) => b.ready) ?? [];

  return (
    <div style={{ padding: 16, overflow: 'auto', height: '100%', boxSizing: 'border-box', color: '#e8eaed' }}>
      <div style={{ display: 'flex', alignItems: 'center', gap: 12, marginBottom: 12, flexWrap: 'wrap' }}>
        <h2 style={{ margin: 0, fontSize: 18 }}>{lang === 'zh' ? '创作' : 'Studio'}</h2>
        {(['generate', 'queue', 'gallery', 'engine'] as Tab[]).map((t) => (
          <button
            key={t}
            className={`btn${tab === t ? '' : ' ghost'}`}
            onClick={() => setTab(t)}
          >
            {t === 'generate' && '生成'}
            {t === 'queue' && `队列${snap ? ` (${snap.counts.running + snap.counts.queued})` : ''}`}
            {t === 'gallery' && '作品库'}
            {t === 'engine' && '引擎与模型'}
          </button>
        ))}
        <div style={{ flex: 1 }} />
        <span
          style={{
            fontSize: 12,
            padding: '4px 10px',
            borderRadius: 999,
            background: readiness?.ready ? '#173b2a' : '#3a2f18',
            color: readiness?.ready ? '#6fcf97' : '#f2b84a',
          }}
        >
          {readiness?.ready ? '已就绪 · 可以开始创作' : '未就绪 · 请先完成准备'}
        </span>
      </div>

      {snap && !snap.platform_supported && (
        <div className="banner err" style={{ marginBottom: 12 }}>{snap.platform_detail}</div>
      )}
      {snap && snap.queue_paused && (
        <div className="banner warn" style={{ marginBottom: 12 }}>队列已暂停，新任务不会开始</div>
      )}

      {readiness && (
        <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fit, minmax(260px, 1fr))', gap: 10, marginBottom: 14 }}>
          <div style={{ border: `1px solid ${readiness.env_ok ? '#2f6f4f' : '#7a5a24'}`, borderRadius: 10, padding: 12, background: readiness.env_ok ? '#14231b' : '#231d12' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 6 }}>
              <b style={{ fontSize: 13 }}>1. 运行环境</b>
              <span style={{ fontSize: 11, padding: '2px 8px', borderRadius: 999, background: readiness.env_ok ? '#1f5137' : '#5a3f1a', color: readiness.env_ok ? '#9be7bd' : '#f2c46b' }}>
                {readiness.env_ok ? '✓ 已就绪' : '未准备好'}
              </span>
            </div>
            <div style={{ fontSize: 12, color: '#b7bcc2', lineHeight: 1.6 }}>
              {gpus.length > 0 && (
                <div>{gpus.map((g) => `GPU ${g.index}: ${g.name} ${Math.round(g.vram_total_mb / 1024)} GB`).join(' · ')}</div>
              )}
              <div style={{ color: readiness.ffmpeg_ready ? '#9be7bd' : '#f2c46b' }}>{readiness.ffmpeg_detail}</div>
            </div>
            {ffmpegBusy && (
              <div style={{ marginTop: 8 }}>
                <div style={{ fontSize: 12, color: '#e8eaed', marginBottom: 4 }}>
                  {ffmpegSetup?.state === 'extracting'
                    ? '正在解压 FFmpeg…'
                    : `正在下载 FFmpeg · ${fmtPct(ffmpegSetup?.downloaded_bytes ?? 0, ffmpegSetup?.total_bytes ?? 0)}%`}
                </div>
                <div style={{ height: 6, background: '#2a2c2f', borderRadius: 999, overflow: 'hidden' }}>
                  <div
                    style={{
                      height: '100%',
                      width: `${ffmpegSetup?.state === 'extracting' ? 100 : fmtPct(ffmpegSetup?.downloaded_bytes ?? 0, ffmpegSetup?.total_bytes ?? 0)}%`,
                      background: '#6fcf97',
                      transition: 'width 0.3s',
                    }}
                  />
                </div>
                {ffmpegSetup?.message && <div style={{ fontSize: 11, color: '#9aa0a6', marginTop: 4 }}>{ffmpegSetup.message}</div>}
              </div>
            )}
            {ffmpegSetup?.state === 'failed' && ffmpegSetup.message && (
              <div style={{ fontSize: 11, color: '#f28b82', marginTop: 6, wordBreak: 'break-all' }}>{ffmpegSetup.message}</div>
            )}
            {!readiness.ffmpeg_ready && (
              <div style={{ display: 'flex', gap: 8, marginTop: 10, flexWrap: 'wrap' }}>
                <button
                  className="btn"
                  disabled={!readiness.platform_ok || ffmpegBusy}
                  onClick={startFfmpegInstall}
                >
                  {ffmpegBusy ? '下载中…' : '下载 FFmpeg'}
                </button>
              </div>
            )}
          </div>

          <div style={{ border: `1px solid ${readiness.engine_ready ? '#2f6f4f' : '#7a5a24'}`, borderRadius: 10, padding: 12, background: readiness.engine_ready ? '#14231b' : '#231d12' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 6 }}>
              <b style={{ fontSize: 13 }}>2. tela 引擎</b>
              <span style={{ fontSize: 11, padding: '2px 8px', borderRadius: 999, background: readiness.engine_ready ? '#1f5137' : '#5a3f1a', color: readiness.engine_ready ? '#9be7bd' : '#f2c46b' }}>
                {readiness.engine_ready ? '✓ 已就绪' : '未准备好'}
              </span>
            </div>
            <div style={{ fontSize: 12, color: '#b7bcc2', lineHeight: 1.6 }}>{readiness.engine_detail}</div>
            {engineBusy && (
              <div style={{ marginTop: 8 }}>
                <div style={{ fontSize: 12, color: '#e8eaed', marginBottom: 4 }}>
                  {engineSetup?.state === 'extracting'
                    ? '正在解压引擎…'
                    : `正在下载 v${engineSetup?.version} · ${fmtPct(engineSetup?.downloaded_bytes ?? 0, engineSetup?.total_bytes ?? 0)}%`}
                </div>
                <div style={{ height: 6, background: '#2a2c2f', borderRadius: 999, overflow: 'hidden' }}>
                  <div
                    style={{
                      height: '100%',
                      width: `${engineSetup?.state === 'extracting' ? 100 : fmtPct(engineSetup?.downloaded_bytes ?? 0, engineSetup?.total_bytes ?? 0)}%`,
                      background: '#6fcf97',
                      transition: 'width 0.3s',
                    }}
                  />
                </div>
                {engineSetup?.message && <div style={{ fontSize: 11, color: '#9aa0a6', marginTop: 4 }}>{engineSetup.message}</div>}
              </div>
            )}
            {engineSetup?.state === 'failed' && engineSetup.message && (
              <div style={{ fontSize: 11, color: '#f28b82', marginTop: 6, wordBreak: 'break-all' }}>{engineSetup.message}</div>
            )}
            {engineSetupMsg && <div style={{ fontSize: 11, color: '#f28b82', marginTop: 6 }}>{engineSetupMsg}</div>}
            <div style={{ display: 'flex', gap: 8, marginTop: 10, flexWrap: 'wrap' }}>
              {!readiness.engine_ready && (
                <button
                  className="btn"
                  disabled={engineBusy}
                  onClick={startEngineInstall}
                >
                  {engineBusy ? '下载中…' : `一键下载引擎 v${readiness.engine_latest_version}`}
                </button>
              )}
              {readiness.engine_ready && readiness.engine_update_available && (
                <button className="btn" disabled={engineBusy} onClick={startEngineInstall}>
                  {engineBusy ? '更新中…' : `更新到 v${readiness.engine_latest_version}`}
                </button>
              )}
              <button className="btn ghost" onClick={() => setTab('engine')}>查看设置</button>
            </div>
          </div>

          <div style={{ border: `1px solid ${readiness.models_ready ? '#2f6f4f' : '#7a5a24'}`, borderRadius: 10, padding: 12, background: readiness.models_ready ? '#14231b' : '#231d12' }}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 6 }}>
              <b style={{ fontSize: 13 }}>3. 模型</b>
              <span style={{ fontSize: 11, padding: '2px 8px', borderRadius: 999, background: readiness.models_ready ? '#1f5137' : '#5a3f1a', color: readiness.models_ready ? '#9be7bd' : '#f2c46b' }}>
                {readiness.models_ready ? '✓ 已就绪' : '未准备好'}
              </span>
            </div>
            <div style={{ fontSize: 12, color: '#b7bcc2', lineHeight: 1.6 }}>
              {readiness.models_ready
                ? `已安装 ${readiness.installed_models}/${readiness.total_models} 个模型文件（${readyBundles.map((b) => b.display_name).join('、')}）`
                : `已安装 ${readiness.installed_models}/${readiness.total_models} 个模型文件，至少需要完成一个模型套餐`}
            </div>
            {modelBusy && (
              <div style={{ marginTop: 8 }}>
                <div style={{ fontSize: 12, color: '#e8eaed', marginBottom: 4 }}>
                  {modelDownload?.display_name ?? '准备下载'}
                  {' · '}
                  {fmtPct(modelDownload?.downloaded_bytes ?? 0, modelDownload?.total_bytes ?? 0)}%
                  {modelDownload?.queued ? ` · 队列还有 ${modelDownload.queued} 个` : ''}
                </div>
                <div style={{ height: 6, background: '#2a2c2f', borderRadius: 999, overflow: 'hidden' }}>
                  <div
                    style={{
                      height: '100%',
                      width: `${fmtPct(modelDownload?.downloaded_bytes ?? 0, modelDownload?.total_bytes ?? 0)}%`,
                      background: '#6fcf97',
                      transition: 'width 0.3s',
                    }}
                  />
                </div>
                <div style={{ fontSize: 11, color: '#9aa0a6', marginTop: 4 }}>
                  {fmtBytes(modelDownload?.downloaded_bytes)} / {fmtBytes(modelDownload?.total_bytes)}
                </div>
              </div>
            )}
            {modelDownload?.error && (
              <div style={{ fontSize: 11, color: '#f28b82', marginTop: 6, wordBreak: 'break-all' }}>{modelDownload.error}</div>
            )}
            <div style={{ display: 'flex', gap: 8, marginTop: 10, flexWrap: 'wrap' }}>
              {!readiness.models_ready && (
                <button
                  className="btn"
                  disabled={modelBusy}
                  onClick={() => startBundleDownload(readiness.recommended_bundle)}
                >
                  {modelBusy ? '下载中…' : '一键下载推荐模型套餐'}
                </button>
              )}
              <button className="btn ghost" onClick={() => setTab('engine')}>
                {readiness.models_ready ? '管理模型' : '查看全部套餐'}
              </button>
            </div>
          </div>
        </div>
      )}

      {readiness && (
        <div
          className={readiness.ready ? 'banner' : 'banner warn'}
          style={{ marginBottom: 12, background: readiness.ready ? '#173b2a' : undefined, color: readiness.ready ? '#9be7bd' : undefined, borderColor: readiness.ready ? '#2f6f4f' : undefined }}
        >
          {readiness.ready
            ? '引擎与模型都已准备好，可以开始创作。'
            : `完成以上准备后才能开始创作：${[
                readiness.env_ok ? '' : '运行环境',
                readiness.engine_ready ? '' : 'tela 引擎',
                readiness.ffmpeg_ready ? '' : 'FFmpeg',
                readiness.models_ready ? '' : '模型',
              ]
                .filter(Boolean)
                .join('、')}`}
          {!readiness.ready && (
            <button
              className="btn"
              style={{ marginLeft: 'auto', flex: 'none' }}
              disabled={engineBusy || ffmpegBusy || modelBusy}
              onClick={startAllDownloads}
            >
              {engineBusy || ffmpegBusy || modelBusy ? '下载中…' : '一键下载'}
            </button>
          )}
        </div>
      )}

      {tab === 'generate' && (
        <>
          <div style={sectionStyle}>
            <div style={rowStyle}>
              <div style={fieldStyle}>
                <label style={labelStyle}>模式</label>
                <Select
                  ariaLabel="模式"
                  value={form.kind}
                  options={[
                    { value: 'video', label: '视频生成' },
                    { value: 'image', label: '图片生成' },
                    { value: 'swap', label: '角色替换' },
                    { value: 'upscale', label: 'AI 放大' },
                  ]}
                  onChange={(v) => setForm({ ...form, kind: v as Kind })}
                />
              </div>
              {form.kind !== 'upscale' && (
                <div style={{ ...fieldStyle, flex: '2 1 280px' }}>
                  <label style={labelStyle}>模型（已安装）</label>
                  {installedModels.length > 0 ? (
                    <Select
                      ariaLabel="模型"
                      value={form.model}
                      options={[
                        ...installedModels.map((m) => ({
                          value: m.filename,
                          label: `${m.display_name} · ${m.filename}`,
                        })),
                        ...(form.model && !installedModels.some((m) => m.filename === form.model)
                          ? [{ value: form.model, label: form.model }]
                          : []),
                      ]}
                      onChange={(v) => setForm({ ...form, model: v })}
                    />
                  ) : (
                    <input
                      style={inputStyle}
                      value={form.model}
                      onChange={(e) => setForm({ ...form, model: e.target.value })}
                      placeholder="请先下载模型"
                      disabled
                    />
                  )}
                </div>
              )}
              {form.kind === 'upscale' && (
                <div style={fieldStyle}>
                  <label style={labelStyle}>放大器</label>
                  <input
                    style={inputStyle}
                    value={form.upscaler}
                    onChange={(e) => setForm({ ...form, upscaler: e.target.value })}
                    placeholder="relayvsr"
                  />
                </div>
              )}
            </div>
          </div>

          <div style={sectionStyle}>
            <label style={labelStyle}>提示词</label>
            <textarea
              style={{ ...inputStyle, minHeight: 90, resize: 'vertical' }}
              value={form.prompt}
              disabled={form.kind === 'upscale'}
              onChange={(e) => setForm({ ...form, prompt: e.target.value })}
              placeholder={form.kind === 'upscale' ? '放大模式不需要提示词' : '描述画面；参考素材用 <Picture 1>、<Video 1>、<Audio 1> 引用'}
            />
            <div style={{ marginTop: 10 }}>
              <span style={labelStyle}>参考素材</span>
              <div style={{ display: 'flex', gap: 8, flexWrap: 'wrap' }}>
                {(form.kind === 'upscale'
                  ? ['image', 'video']
                  : ['image', 'video', 'audio', 'first_frame', 'last_frame']
                ).map((role) => (
                  <button key={role} className="btn ghost" onClick={() => addRef(role)}>
                    + {ROLE_LABEL[role]}
                  </button>
                ))}
              </div>
              {refs.length > 0 && (
                <div style={{ marginTop: 8 }}>
                  {refs.map((r, i) => (
                    <div key={`${r.path}-${i}`} style={{ display: 'flex', alignItems: 'center', gap: 8, marginBottom: 6 }}>
                      <span style={{ fontSize: 12, color: '#9aa0a6', width: 60 }}>{ROLE_LABEL[r.role]}</span>
                      <span style={{ fontSize: 12, flex: 1, wordBreak: 'break-all' }}>{r.path}</span>
                      <button
                        className="btn ghost"
                        onClick={() => setRefs(refs.filter((_, idx) => idx !== i))}
                      >
                        移除
                      </button>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>

          <div style={sectionStyle}>
            <div style={rowStyle}>
              <div style={fieldStyle}>
                <label style={labelStyle}>分辨率（宽x高）</label>
                <input style={inputStyle} value={form.size} onChange={(e) => setForm({ ...form, size: e.target.value })} />
              </div>
              {form.kind !== 'image' && (
                <div style={fieldStyle}>
                  <label style={labelStyle}>帧数</label>
                  <input style={inputStyle} value={form.frames} onChange={(e) => setForm({ ...form, frames: e.target.value })} />
                </div>
              )}
              <div style={fieldStyle}>
                <label style={labelStyle}>Seed</label>
                <input style={inputStyle} value={form.seed} onChange={(e) => setForm({ ...form, seed: e.target.value })} />
              </div>
              <div style={fieldStyle}>
                <label style={labelStyle}>步数（可选）</label>
                <input style={inputStyle} value={form.steps} onChange={(e) => setForm({ ...form, steps: e.target.value })} />
              </div>
              <div style={fieldStyle}>
                <label style={labelStyle}>显存预算 GB（可选）</label>
                <input style={inputStyle} value={form.vram} onChange={(e) => setForm({ ...form, vram: e.target.value })} />
              </div>
            </div>
            <div style={{ marginTop: 12, display: 'flex', alignItems: 'center', gap: 12 }}>
              <button className="btn" disabled={submitting || !readiness?.ready} onClick={submit}>
                {!readiness?.ready ? '请先完成引擎与模型准备' : submitting ? '提交中…' : '预检并加入队列'}
              </button>
              {!readiness?.ready && (
                <button className="btn ghost" onClick={() => setTab('engine')}>去准备</button>
              )}
              {gpus.length > 0 && (
                <span style={{ fontSize: 12, color: '#9aa0a6' }}>
                  {gpus.map((g) => `GPU ${g.index}: ${g.name} ${Math.round(g.vram_used_mb / 1024)}/${Math.round(g.vram_total_mb / 1024)} GB`).join(' · ')}
                </span>
              )}
            </div>
          </div>

          {issues.length > 0 && (
            <div style={sectionStyle}>
              <b style={{ fontSize: 13 }}>预检问题</b>
              <ul style={{ margin: '8px 0 0', paddingLeft: 18, fontSize: 13 }}>
                {issues.map((it, i) => (
                  <li key={i} style={{ color: it.level === 'error' ? '#f28b82' : '#fbbc04' }}>
                    {it.message} <span style={{ color: '#6b7075' }}>({it.code})</span>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </>
      )}

      {tab === 'queue' && (
        <div style={sectionStyle}>
          <div style={{ display: 'flex', gap: 8, marginBottom: 10, flexWrap: 'wrap' }}>
            <button className="btn ghost" onClick={() => (snap?.queue_paused ? resumeQueue() : pauseQueue()).then(refresh)}>
              {snap?.queue_paused ? '恢复队列' : '暂停队列'}
            </button>
            <button className="btn ghost" onClick={refresh}>刷新</button>
            {leases.length > 0 && (
              <span style={{ fontSize: 12, color: '#9aa0a6', alignSelf: 'center' }}>
                显卡占用：{leases.map((l) => `GPU ${l.device} · ${l.label}`).join('；')}
              </span>
            )}
          </div>
          {jobs.length === 0 && <div style={{ fontSize: 13, color: '#9aa0a6' }}>还没有任务</div>}
          {jobs.map((job) => (
            <div key={job.id} style={{ borderTop: '1px solid #2a2c2f', padding: '10px 0' }}>
              <div style={{ display: 'flex', gap: 10, alignItems: 'center', flexWrap: 'wrap' }}>
                <b style={{ fontSize: 13 }}>{job.kind}</b>
                <span style={{ fontSize: 12, color: job.status === 'failed' ? '#f28b82' : job.status === 'succeeded' ? '#6fcf97' : '#fbbc04' }}>
                  {statusText(job)}
                </span>
                {typeof job.progress === 'number' && (job.status === 'running' || job.status === 'preparing') && (
                  <span style={{ fontSize: 12, color: '#9aa0a6' }}>{Math.round(job.progress * 100)}%</span>
                )}
                <span style={{ fontSize: 12, color: '#6b7075' }}>{job.id} · {fmtTime(job.created_at)}</span>
                <span style={{ fontSize: 12, color: '#6b7075' }}>{job.source === 'local' ? '本机' : job.source}</span>
                <div style={{ flex: 1 }} />
                {(job.status === 'queued' || job.status === 'running' || job.status === 'preparing' || job.status === 'finishing') && (
                  <button className="btn ghost" onClick={() => cancelMediaJob(job.id).then(refresh)}>取消</button>
                )}
                {(job.status === 'failed' || job.status === 'canceled' || job.status === 'interrupted') && (
                  <button className="btn ghost" onClick={() => retryMediaJob(job.id).then(refresh)}>重试</button>
                )}
                <button className="btn ghost" onClick={() => showDetail(job)}>详情</button>
              </div>
              {job.error_detail && job.status === 'failed' && (
                <div style={{ fontSize: 12, color: '#f28b82', marginTop: 6, wordBreak: 'break-all' }}>
                  {job.error_code}: {job.error_detail.slice(0, 300)}
                </div>
              )}
            </div>
          ))}
          {detailJob && (
            <div style={{ marginTop: 14, borderTop: '1px solid #2a2c2f', paddingTop: 10 }}>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center' }}>
                <b style={{ fontSize: 13 }}>任务 {detailJob.id}</b>
                <button className="btn ghost" onClick={() => setDetailJob(null)}>关闭</button>
              </div>
              <pre style={{ fontSize: 11, color: '#9aa0a6', whiteSpace: 'pre-wrap', wordBreak: 'break-all', maxHeight: 240, overflow: 'auto' }}>
                {detailJob.argv_json ?? '（尚未生成参数）\n' + jobLog}
              </pre>
            </div>
          )}
        </div>
      )}

      {tab === 'gallery' && (
        <div style={sectionStyle}>
          <div style={{ display: 'flex', gap: 8, marginBottom: 10, flexWrap: 'wrap' }}>
            {(['all', 'video', 'image'] as const).map((k) => (
              <button key={k} className={`btn${galleryKind === k ? '' : ' ghost'}`} onClick={() => setGalleryKind(k)}>
                {k === 'all' ? '全部' : k === 'video' ? '视频' : '图片'}
              </button>
            ))}
            <button className={`btn${galleryStarred ? '' : ' ghost'}`} onClick={() => setGalleryStarred(!galleryStarred)}>
              ★ 仅收藏
            </button>
            <button className="btn ghost" onClick={refreshOutputs}>刷新</button>
          </div>
          {outputs.length === 0 && <div style={{ fontSize: 13, color: '#9aa0a6' }}>还没有作品</div>}
          <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(220px, 1fr))', gap: 12 }}>
            {outputs.map((out) => (
              <div key={out.id} style={{ border: '1px solid #2a2c2f', borderRadius: 8, overflow: 'hidden', background: '#111214' }}>
                <div style={{ height: 150, background: '#000', display: 'flex', alignItems: 'center', justifyContent: 'center' }}>
                  {out.kind === 'video' ? (
                    <video src={outputFileUrl(out.id)} controls style={{ width: '100%', height: '100%', objectFit: 'contain' }} />
                  ) : (
                    <img src={outputFileUrl(out.id)} alt="" style={{ width: '100%', height: '100%', objectFit: 'contain' }} />
                  )}
                </div>
                <div style={{ padding: 8, fontSize: 12 }}>
                  <div style={{ color: '#9aa0a6' }}>{fmtTime(out.created_at)} · {fmtBytes(out.bytes)}</div>
                  <div style={{ display: 'flex', gap: 6, marginTop: 6, flexWrap: 'wrap' }}>
                    <button className="btn ghost" onClick={() => starOutput(out.id, !out.starred).then(refreshOutputs)}>
                      {out.starred ? '★ 已收藏' : '☆ 收藏'}
                    </button>
                    <button
                      className="btn ghost"
                      onClick={async () => {
                        const dir = await pickFolder();
                        if (!dir.ok || !dir.path) return;
                        const res = await exportOutput(out.id, dir.path);
                        onToast(res.ok ? '已导出' : res.error ?? '导出失败');
                      }}
                    >
                      导出
                    </button>
                    <button
                      className="btn ghost"
                      onClick={() => {
                        if (!window.confirm('确定删除这个作品？')) return;
                        deleteOutput(out.id).then(refreshOutputs);
                      }}
                    >
                      删除
                    </button>
                  </div>
                </div>
              </div>
            ))}
          </div>
        </div>
      )}

      {tab === 'engine' && (
        <>
          <div style={sectionStyle}>
            <b style={{ fontSize: 13 }}>引擎状态</b>
            <div style={{ fontSize: 13, marginTop: 8, lineHeight: 1.8 }}>
              <div>状态：{engine?.available ? `已找到 · ${engine.version ?? '版本未知'}` : engine?.detail ?? '未检测'}</div>
              <div>路径：{engine?.path ?? '—'}</div>
              <div>doctor：{snap?.doctor_ok == null ? '未运行' : snap.doctor_ok ? '通过' : '未通过'}</div>
              <div>模型目录：{snap?.models_dir ?? '—'}</div>
              <div>输出目录：{snap?.output_dir ?? '—'}</div>
              <div>显卡：{gpus.length ? gpus.map((g) => `GPU ${g.index} ${g.name} (${g.arch ?? '未知架构'}) ${Math.round(g.vram_total_mb / 1024)} GB`).join('；') : '未检测到 NVIDIA 显卡'}</div>
              <div>显卡模式：{snap?.gpu.mode === 'partition' ? '按卡分工' : '单卡互斥'} · LLM 用 GPU {snap?.gpu.llm_device ?? 0} · 创作用 GPU {snap?.gpu.media_device ?? 0}</div>
            </div>
            {engineBusy && (
              <div style={{ marginTop: 10 }}>
                <div style={{ fontSize: 12, marginBottom: 4 }}>
                  {engineSetup?.state === 'extracting'
                    ? '正在解压引擎…'
                    : `正在下载 v${engineSetup?.version} · ${fmtPct(engineSetup?.downloaded_bytes ?? 0, engineSetup?.total_bytes ?? 0)}%`}
                </div>
                <div style={{ height: 6, background: '#2a2c2f', borderRadius: 999, overflow: 'hidden' }}>
                  <div
                    style={{
                      height: '100%',
                      width: `${engineSetup?.state === 'extracting' ? 100 : fmtPct(engineSetup?.downloaded_bytes ?? 0, engineSetup?.total_bytes ?? 0)}%`,
                      background: '#6fcf97',
                    }}
                  />
                </div>
                {engineSetup?.message && <div style={{ fontSize: 11, color: '#9aa0a6', marginTop: 4 }}>{engineSetup.message}</div>}
              </div>
            )}
            {engineSetup?.state === 'failed' && engineSetup.message && (
              <div style={{ fontSize: 12, color: '#f28b82', marginTop: 8, wordBreak: 'break-all' }}>安装失败：{engineSetup.message}</div>
            )}
            <div style={{ display: 'flex', gap: 8, marginTop: 10, flexWrap: 'wrap' }}>
              {!engine?.available && (
                <button className="btn" disabled={engineBusy} onClick={startEngineInstall}>
                  {engineBusy ? '下载中…' : `一键下载引擎 v${catalog?.engine_latest_version ?? '0.5.25'}`}
                </button>
              )}
              {engine?.available && readiness?.engine_update_available && (
                <button className="btn" disabled={engineBusy} onClick={startEngineInstall}>
                  {engineBusy ? '更新中…' : `更新到 v${catalog?.engine_latest_version ?? readiness.engine_latest_version}`}
                </button>
              )}
              <button className="btn ghost" onClick={() => probeEngine().then(refresh)}>重新检测引擎</button>
              <button className="btn ghost" onClick={onDoctor}>运行 doctor</button>
            </div>
          </div>

          <div style={sectionStyle}>
            <b style={{ fontSize: 13 }}>FFmpeg 运行库</b>
            <div style={{ fontSize: 13, marginTop: 8, lineHeight: 1.8 }}>
              <div>状态：{readiness?.ffmpeg_ready ? readiness.ffmpeg_detail : '未找到 FFmpeg'}</div>
              <div style={{ color: '#9aa0a6', fontSize: 12 }}>仅对 tela 子进程生效，不影响系统 PATH。</div>
            </div>
            {ffmpegBusy && (
              <div style={{ marginTop: 8 }}>
                <div style={{ fontSize: 12, marginBottom: 4 }}>
                  {ffmpegSetup?.state === 'extracting'
                    ? '正在解压 FFmpeg…'
                    : `正在下载 FFmpeg · ${fmtPct(ffmpegSetup?.downloaded_bytes ?? 0, ffmpegSetup?.total_bytes ?? 0)}%`}
                </div>
                <div style={{ height: 6, background: '#2a2c2f', borderRadius: 999, overflow: 'hidden' }}>
                  <div
                    style={{
                      height: '100%',
                      width: `${ffmpegSetup?.state === 'extracting' ? 100 : fmtPct(ffmpegSetup?.downloaded_bytes ?? 0, ffmpegSetup?.total_bytes ?? 0)}%`,
                      background: '#6fcf97',
                    }}
                  />
                </div>
              </div>
            )}
            {ffmpegSetup?.state === 'failed' && ffmpegSetup.message && (
              <div style={{ fontSize: 12, color: '#f28b82', marginTop: 8, wordBreak: 'break-all' }}>安装失败：{ffmpegSetup.message}</div>
            )}
            <div style={{ display: 'flex', gap: 8, marginTop: 10, flexWrap: 'wrap' }}>
              {!readiness?.ffmpeg_ready && (
                <button className="btn" disabled={!snap?.platform_supported || ffmpegBusy} onClick={startFfmpegInstall}>
                  {ffmpegBusy ? '下载中…' : '下载 FFmpeg'}
                </button>
              )}
              <button className="btn ghost" onClick={() => onDoctor()}>用 doctor 复查</button>
            </div>
          </div>

          <div style={sectionStyle}>
            <b style={{ fontSize: 13 }}>设置</b>
            {engineForm ? (
              <div style={{ marginTop: 10 }}>
                <div style={rowStyle}>
                  <div style={{ ...fieldStyle, flex: '2 1 280px' }}>
                    <label style={labelStyle}>tela 可执行文件（名称或绝对路径）</label>
                    <input
                      style={inputStyle}
                      value={engineForm.tela_bin}
                      onChange={(e) => setEngineForm({ ...engineForm, tela_bin: e.target.value })}
                    />
                  </div>
                  <div style={{ ...fieldStyle, flex: '2 1 280px' }}>
                    <label style={labelStyle}>模型目录（TELA_MODELS，留空自动）</label>
                    <div style={{ display: 'flex', gap: 6 }}>
                      <input
                        style={inputStyle}
                        value={engineForm.models_dir}
                        onChange={(e) => setEngineForm({ ...engineForm, models_dir: e.target.value })}
                      />
                      <button
                        className="btn ghost"
                        onClick={async () => {
                          const dir = await pickFolder();
                          if (dir.ok && dir.path) setEngineForm({ ...engineForm, models_dir: dir.path });
                        }}
                      >
                        选择
                      </button>
                    </div>
                  </div>
                  <div style={{ ...fieldStyle, flex: '2 1 280px' }}>
                    <label style={labelStyle}>FFmpeg 目录（可选）</label>
                    <input
                      style={inputStyle}
                      value={engineForm.ffmpeg_dir}
                      onChange={(e) => setEngineForm({ ...engineForm, ffmpeg_dir: e.target.value })}
                    />
                  </div>
                </div>
                <div style={{ ...rowStyle, marginTop: 10 }}>
                  <div style={fieldStyle}>
                    <label style={labelStyle}>显卡模式</label>
                    <Select
                      ariaLabel="显卡模式"
                      value={engineForm.gpu_mode}
                      options={[
                        { value: 'exclusive', label: '单卡互斥（默认）' },
                        { value: 'partition', label: '按卡分工（多卡）' },
                      ]}
                      onChange={(v) => setEngineForm({ ...engineForm, gpu_mode: v })}
                    />
                  </div>
                  <div style={fieldStyle}>
                    <label style={labelStyle}>创作 GPU（留空自动）</label>
                    <input
                      style={inputStyle}
                      value={engineForm.gpu_device}
                      onChange={(e) => setEngineForm({ ...engineForm, gpu_device: e.target.value })}
                      placeholder="0"
                    />
                  </div>
                  <div style={{ ...fieldStyle, display: 'flex', alignItems: 'center', gap: 8, paddingBottom: 6 }}>
                    <input
                      type="checkbox"
                      checked={engineForm.auto_yield}
                      onChange={(e) => setEngineForm({ ...engineForm, auto_yield: e.target.checked })}
                    />
                    <span style={{ fontSize: 13 }}>自动互让（对方空闲时）</span>
                  </div>
                  <div style={{ paddingBottom: 2 }}>
                    <button className="btn" onClick={saveEngineForm}>保存</button>
                  </div>
                </div>
              </div>
            ) : (
              <div style={{ fontSize: 13, color: '#9aa0a6', marginTop: 8 }}>读取配置中…</div>
            )}
          </div>

          <div style={sectionStyle}>
            <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap' }}>
              <b style={{ fontSize: 13 }}>模型套餐</b>
              <span style={{ fontSize: 12, color: '#9aa0a6' }}>
                下载走 Hugging Face 镜像（hf-mirror.com），失败自动切换官方源；全部校验 SHA-256。
              </span>
            </div>
            {modelBusy && (
              <div style={{ marginTop: 10 }}>
                <div style={{ fontSize: 12, marginBottom: 4 }}>
                  {modelDownload?.display_name ?? '准备下载'}
                  {' · '}
                  {fmtPct(modelDownload?.downloaded_bytes ?? 0, modelDownload?.total_bytes ?? 0)}%
                  {modelDownload?.queued ? ` · 队列还有 ${modelDownload.queued} 个` : ''}
                </div>
                <div style={{ height: 6, background: '#2a2c2f', borderRadius: 999, overflow: 'hidden' }}>
                  <div
                    style={{
                      height: '100%',
                      width: `${fmtPct(modelDownload?.downloaded_bytes ?? 0, modelDownload?.total_bytes ?? 0)}%`,
                      background: '#6fcf97',
                    }}
                  />
                </div>
              </div>
            )}
            {modelDownload?.error && (
              <div style={{ fontSize: 12, color: '#f28b82', marginTop: 8, wordBreak: 'break-all' }}>{modelDownload.error}</div>
            )}
            <div style={{ display: 'grid', gridTemplateColumns: 'repeat(auto-fill, minmax(280px, 1fr))', gap: 10, marginTop: 12 }}>
              {(catalog?.bundles ?? snap?.catalog_ready ?? []).map((b) => (
                <div
                  key={b.id}
                  style={{
                    border: `1px solid ${b.ready ? '#2f6f4f' : '#3a3d41'}`,
                    borderRadius: 8,
                    padding: 12,
                    background: b.ready ? '#14231b' : '#111214',
                  }}
                >
                  <div style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap' }}>
                    <b style={{ fontSize: 13 }}>{b.display_name}</b>
                    {b.recommended && (
                      <span style={{ fontSize: 10, padding: '2px 6px', borderRadius: 999, background: '#1f3a55', color: '#9ecbff' }}>推荐</span>
                    )}
                    <span style={{ fontSize: 11, color: b.ready ? '#9be7bd' : '#f2c46b' }}>
                      {b.ready ? '✓ 已安装' : `${b.installed_count}/${b.total_count} 文件`}
                    </span>
                  </div>
                  <div style={{ fontSize: 12, color: '#9aa0a6', marginTop: 6, lineHeight: 1.5 }}>{b.description}</div>
                  <div style={{ fontSize: 12, color: '#9aa0a6', marginTop: 6 }}>
                    总计 {fmtBytes(b.total_bytes)} · 最低显存 {b.min_vram_gb} GB
                    {!b.ready && ` · 还需下载 ${fmtBytes(b.missing_bytes)}`}
                  </div>
                  <div style={{ marginTop: 10, display: 'flex', gap: 8, alignItems: 'center' }}>
                    {!b.ready && (
                      <button
                        className="btn"
                        disabled={modelBusy}
                        onClick={() => startBundleDownload(b.id)}
                      >
                        {b.installed_count > 0 ? '下载缺失文件' : '一键下载套餐'}
                      </button>
                    )}
                    {b.ready && <span style={{ fontSize: 12, color: '#9be7bd' }}>可用于创作</span>}
                  </div>
                </div>
              ))}
            </div>
            {catalog && catalog.models.length > 0 && (
              <div style={{ marginTop: 14 }}>
                <b style={{ fontSize: 12, color: '#9aa0a6' }}>模型文件清单</b>
                <div style={{ marginTop: 6, fontSize: 12 }}>
                  {catalog.models.map((m) => (
                    <div key={m.id} style={{ display: 'flex', gap: 8, alignItems: 'center', padding: '4px 0', borderTop: '1px solid #24262a' }}>
                      <span style={{ width: 18, color: m.installed ? '#6fcf97' : '#6b7075' }}>{m.installed ? '✓' : '·'}</span>
                      <span style={{ flex: 1, wordBreak: 'break-all' }}>{m.display_name}</span>
                      <span style={{ color: '#6b7075' }}>{m.subdir}/{m.filename}</span>
                      <span style={{ color: '#9aa0a6', whiteSpace: 'nowrap' }}>{fmtBytes(m.size_bytes)}</span>
                      {!m.installed && (
                        <button
                          className="btn"
                          style={{ padding: '2px 8px', fontSize: 11 }}
                          disabled={modelBusy}
                          onClick={() => startModelDownload(m.id)}
                        >
                          一键下载
                        </button>
                      )}
                      {m.managed && (
                        <button
                          className="btn ghost"
                          style={{ padding: '2px 8px', fontSize: 11 }}
                          onClick={async () => {
                            if (!window.confirm(`确定删除 ${m.display_name}？`)) return;
                            const res = await deleteMediaModel(m.id);
                            if (!res.ok) onToast(res.error ?? '删除失败');
                            else {
                              onToast(lang === 'zh' ? '已删除' : 'Deleted');
                              refresh();
                              refreshCatalog();
                            }
                          }}
                        >
                          删除
                        </button>
                      )}
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
        </>
      )}

      {snap && !snap.settings.setup_done && !wizardDismissed && (
        <div
          style={{
            position: 'fixed',
            inset: 0,
            background: 'rgba(0,0,0,0.6)',
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'center',
            zIndex: 900,
          }}
        >
          <div
            style={{
              width: 560,
              maxWidth: '92vw',
              maxHeight: '88vh',
              overflow: 'auto',
              background: '#17181a',
              border: '1px solid #33363a',
              borderRadius: 12,
              padding: 20,
              color: '#e8eaed',
              boxShadow: '0 12px 40px rgba(0,0,0,0.5)',
            }}
          >
            <div style={{ display: 'flex', alignItems: 'center', gap: 10, marginBottom: 6 }}>
              <h3 style={{ margin: 0, fontSize: 17 }}>创作环境向导</h3>
              <span style={{ fontSize: 11, padding: '2px 8px', borderRadius: 999, background: readiness?.ready ? '#1f5137' : '#5a3f1a', color: readiness?.ready ? '#9be7bd' : '#f2c46b' }}>
                {readiness?.ready ? '全部就绪' : '还差几步'}
              </span>
            </div>
            <p style={{ margin: '0 0 12px', fontSize: 12, color: '#9aa0a6', lineHeight: 1.6 }}>
              按顺序准备好显卡环境、tela 引擎、FFmpeg 和模型。全部完成后才能开始创作；已有 ComfyUI 或 Hugging Face 缓存的模型会自动复用。
            </p>
            <div style={{ display: 'flex', flexDirection: 'column', gap: 8 }}>
              {[
                {
                  key: 'env',
                  title: '1. 运行环境与显卡',
                  ok: !!readiness?.env_ok,
                  detail: snap.readiness.env_detail,
                  action: null as React.ReactNode,
                },
                {
                  key: 'engine',
                  title: '2. tela 引擎',
                  ok: !!readiness?.engine_ready,
                  detail: snap.readiness.engine_detail,
                  action: !readiness?.engine_ready ? (
                    <button className="btn" disabled={engineBusy} onClick={startEngineInstall}>
                      {engineBusy ? '下载中…' : `一键下载 v${snap.readiness.engine_latest_version}`}
                    </button>
                  ) : null,
                },
                {
                  key: 'ffmpeg',
                  title: '3. FFmpeg',
                  ok: !!readiness?.ffmpeg_ready,
                  detail: snap.readiness.ffmpeg_detail,
                  action: !readiness?.ffmpeg_ready ? (
                    <button className="btn" disabled={!snap.readiness.platform_ok || ffmpegBusy} onClick={startFfmpegInstall}>
                      {ffmpegBusy ? '下载中…' : '下载 FFmpeg'}
                    </button>
                  ) : null,
                },
                {
                  key: 'models',
                  title: '4. 模型套餐',
                  ok: !!readiness?.models_ready,
                  detail: readiness?.models_ready
                    ? `已安装 ${readiness.installed_models}/${readiness.total_models} 个模型文件`
                    : `已安装 ${readiness?.installed_models ?? 0}/${readiness?.total_models ?? 0} 个文件，至少完成一个套餐`,
                  action: !readiness?.models_ready ? (
                    <button
                      className="btn"
                      disabled={modelBusy}
                      onClick={() => startBundleDownload(snap.readiness.recommended_bundle)}
                    >
                      {modelBusy ? '下载中…' : '一键下载推荐套餐'}
                    </button>
                  ) : (
                    <button className="btn ghost" onClick={() => { setWizardDismissed(true); setTab('engine'); }}>
                      查看全部
                    </button>
                  ),
                },
              ].map((step) => (
                <div
                  key={step.key}
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: 10,
                    padding: 10,
                    borderRadius: 8,
                    border: `1px solid ${step.ok ? '#2f6f4f' : '#3a3d41'}`,
                    background: step.ok ? '#14231b' : '#111214',
                  }}
                >
                  <span style={{ width: 20, color: step.ok ? '#6fcf97' : '#f2c46b' }}>{step.ok ? '✓' : '○'}</span>
                  <div style={{ flex: 1, minWidth: 0 }}>
                    <div style={{ fontSize: 13, fontWeight: 600 }}>{step.title}</div>
                    <div style={{ fontSize: 12, color: '#9aa0a6', wordBreak: 'break-word' }}>{step.detail}</div>
                  </div>
                  {step.action}
                </div>
              ))}
            </div>
            <div style={{ display: 'flex', gap: 8, justifyContent: 'flex-end', marginTop: 14, flexWrap: 'wrap' }}>
              {!readiness?.ready && (
                <button
                  className="btn amber"
                  disabled={engineBusy || ffmpegBusy || modelBusy}
                  onClick={startAllDownloads}
                >
                  {engineBusy || ffmpegBusy || modelBusy ? '下载中…' : '一键下载'}
                </button>
              )}
              <button className="btn ghost" onClick={() => setWizardDismissed(true)}>稍后设置</button>
              <button
                className="btn"
                disabled={!readiness?.ready || wizardSaving}
                onClick={finishWizard}
              >
                {wizardSaving ? '保存中…' : readiness?.ready ? '完成并进入创作' : '全部就绪后可完成'}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
