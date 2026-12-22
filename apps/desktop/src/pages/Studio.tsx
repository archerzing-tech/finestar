import { useCallback, useEffect, useRef, useState } from 'react';
import { fetchConfig, pickFolder, saveConfig } from '../api';
import Select from '../Select';
import CopyButton from '../CopyButton';
import type { Lang, Page, ServiceSnapshot } from '../types';
import {
  cancelMediaJob,
  fetchMediaCatalog,
  fetchMediaJobs,
  fetchMediaSnapshot,
  installMediaEngine,
  installMediaFfmpeg,
  pauseQueue,
  probeEngine,
  resumeQueue,
  retryMediaJob,
  runDoctor,
  type MediaCatalog,
  type MediaJob,
  type MediaModelView,
  type MediaSnapshot,
} from '../mediaApi';

type StudioTab = 'overview' | 'api' | 'jobs' | 'settings';

type IconName =
  | 'video'
  | 'image'
  | 'chip'
  | 'film'
  | 'cube'
  | 'api'
  | 'gpu'
  | 'download'
  | 'refresh'
  | 'pulse'
  | 'check'
  | 'arrow'
  | 'queue'
  | 'laptop'
  | 'lan'
  | 'globe'
  | 'key';

function Ic({ name, size = 16 }: { name: IconName; size?: number }) {
  const props = {
    width: size,
    height: size,
    viewBox: '0 0 20 20',
    fill: 'none',
    stroke: 'currentColor',
    strokeWidth: 1.4,
    strokeLinecap: 'round' as const,
    strokeLinejoin: 'round' as const,
    'aria-hidden': true,
  };
  switch (name) {
    case 'video':
      return (
        <svg {...props}>
          <rect x="2.4" y="4.4" width="15.2" height="11.2" rx="1.4" />
          <path d="M8.1 7.3l4.6 2.7-4.6 2.7z" fill="currentColor" stroke="none" />
        </svg>
      );
    case 'image':
      return (
        <svg {...props}>
          <rect x="2.4" y="3.8" width="15.2" height="12.4" rx="1.4" />
          <circle cx="6.7" cy="8" r="1.2" />
          <path d="M2.8 14.2l4.4-4.2 3 2.8 2.6-2.4 4.5 4" />
        </svg>
      );
    case 'chip':
      return (
        <svg {...props}>
          <rect x="5.4" y="5.4" width="9.2" height="9.2" rx="1.2" />
          <path d="M8 2.8v2.6M12 2.8v2.6M8 14.6v2.6M12 14.6v2.6M2.8 8h2.6M2.8 12h2.6M14.6 8h2.6M14.6 12h2.6" />
        </svg>
      );
    case 'film':
      return (
        <svg {...props}>
          <rect x="2.6" y="4.4" width="14.8" height="11.2" />
          <path d="M7.2 4.4v11.2M12.8 4.4v11.2M2.6 8h4.6M2.6 12h4.6M12.8 8h4.6M12.8 12h4.6" />
        </svg>
      );
    case 'cube':
      return (
        <svg {...props}>
          <path d="M10 2.6 17 6.3v7.4L10 17.4 3 13.7V6.3z" />
          <path d="M3 6.3l7 3.8 7-3.8M10 10.1v7.3" />
        </svg>
      );
    case 'api':
      return (
        <svg {...props}>
          <circle cx="10" cy="10" r="1.8" />
          <path d="M6.4 6.4a5.1 5.1 0 0 0 0 7.2M13.6 6.4a5.1 5.1 0 0 1 0 7.2M3.7 3.7a8.9 8.9 0 0 0 0 12.6M16.3 3.7a8.9 8.9 0 0 1 0 12.6" />
        </svg>
      );
    case 'gpu':
      return (
        <svg {...props}>
          <rect x="2.4" y="5.4" width="15.2" height="9.2" rx="1.4" />
          <circle cx="8" cy="10" r="2.3" />
          <path d="M12.8 8h2.6M12.8 12h2.6M5 14.6v2.4M15 14.6v2.4" />
        </svg>
      );
    case 'download':
      return (
        <svg {...props}>
          <path d="M10 2.8v9.6M6.1 8.8l3.9 3.9 3.9-3.9M4 16.6h12" />
        </svg>
      );
    case 'refresh':
      return (
        <svg {...props}>
          <path d="M16.2 8.2A6.4 6.4 0 1 0 16 12" />
          <path d="M16.4 3.8v4.4H12" />
        </svg>
      );
    case 'pulse':
      return (
        <svg {...props}>
          <path d="M2.4 10h3.3L8.2 4.8l3.1 10.4 2.2-5.2h4.1" />
        </svg>
      );
    case 'check':
      return (
        <svg {...props}>
          <path d="M4.4 10.5l3.5 3.5 7.7-8.2" />
        </svg>
      );
    case 'arrow':
      return (
        <svg {...props}>
          <path d="M3.5 10h13M11.8 5.3L16.5 10l-4.7 4.7" />
        </svg>
      );
    case 'queue':
      return (
        <svg {...props}>
          <path d="M3.8 5.5h12.4M3.8 10h12.4M3.8 14.5h7.6" />
        </svg>
      );
    case 'laptop':
      return (
        <svg {...props}>
          <rect x="3.4" y="4.4" width="13.2" height="9.2" rx="1.2" />
          <path d="M1.8 16.2h16.4" />
        </svg>
      );
    case 'lan':
      return (
        <svg {...props}>
          <rect x="7.6" y="2.6" width="4.8" height="4.4" rx="1" />
          <rect x="2.4" y="13" width="4.8" height="4.4" rx="1" />
          <rect x="12.8" y="13" width="4.8" height="4.4" rx="1" />
          <path d="M10 7v3M4.8 13v-3h10.4v3" />
        </svg>
      );
    case 'globe':
      return (
        <svg {...props}>
          <circle cx="10" cy="10" r="6.4" />
          <path d="M3.6 10h12.8M10 3.6c2.6 2.1 2.6 10.7 0 12.8M10 3.6c-2.6 2.1-2.6 10.7 0 12.8" />
        </svg>
      );
    default:
      return (
        <svg {...props}>
          <circle cx="6.4" cy="12.8" r="2.6" />
          <path d="M8.5 10.7L16 3.2M13 6.2l2 2M10.8 8.4l1.8 1.8" />
        </svg>
      );
  }
}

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

function fmtPct(done: number, total: number): number {
  if (!total || total <= 0) return 0;
  return Math.max(0, Math.min(100, Math.round((done / total) * 100)));
}

function trimV1(url: string): string {
  return url.endsWith('/v1') ? url.slice(0, -3) : url;
}

function modelKind(m: MediaModelView): { label: string; icon: IconName } {
  const id = `${m.id} ${m.filename}`.toLowerCase();
  if (id.includes('relayvsr') || id.includes('upscal')) return { label: '放大', icon: 'chip' };
  if (id.includes('viggle') || id.includes('swap')) return { label: '角色替换', icon: 'pulse' };
  if (id.includes('image')) return { label: '图片', icon: 'image' };
  return { label: '视频', icon: 'video' };
}

const ENDPOINTS: { method: string; path: string; desc: string }[] = [
  { method: 'GET', path: '/v1/media/models', desc: '查看本机可用的模型文件' },
  { method: 'POST', path: '/v1/media/assets?name=<文件名>', desc: '上传参考素材（图片 / 视频 / 音频）' },
  { method: 'POST', path: '/v1/media/jobs', desc: '提交生成任务（配方 recipe）' },
  { method: 'GET', path: '/v1/media/jobs', desc: '查看任务列表' },
  { method: 'GET', path: '/v1/media/jobs/{id}', desc: '查看任务状态与进度' },
  { method: 'POST', path: '/v1/media/jobs/{id}/cancel', desc: '取消任务' },
  { method: 'GET', path: '/v1/media/jobs/{id}/content', desc: '下载生成结果' },
];

export default function Studio({
  snapshot,
  lang,
  demo,
  onToast,
  onCopy,
  onGo,
}: {
  snapshot: ServiceSnapshot;
  lang: Lang;
  demo: boolean;
  onToast: (msg: string) => void;
  onCopy: (value: string) => void;
  onGo?: (page: Page) => void;
}) {
  const [tab, setTab] = useState<StudioTab>('overview');
  const [snap, setSnap] = useState<MediaSnapshot | null>(null);
  const [jobs, setJobs] = useState<MediaJob[]>([]);
  const [catalog, setCatalog] = useState<MediaCatalog | null>(null);
  const [detailJob, setDetailJob] = useState<MediaJob | null>(null);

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
    if (demo) return;
    const [s, j] = await Promise.all([fetchMediaSnapshot(), fetchMediaJobs()]);
    if (s) setSnap(s);
    setJobs(j);
  }, [demo]);

  const refreshCatalog = useCallback(async () => {
    if (demo) return;
    setCatalog(await fetchMediaCatalog());
  }, [demo]);

  useEffect(() => {
    refresh();
    const timer = window.setInterval(refresh, 2000);
    return () => window.clearInterval(timer);
  }, [refresh]);

  useEffect(() => {
    refreshCatalog();
    const timer = window.setInterval(refreshCatalog, 4000);
    return () => window.clearInterval(timer);
  }, [refreshCatalog]);

  useEffect(() => {
    if (engineLoaded.current || demo) return;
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
  }, [demo]);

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

  const readiness = snap?.readiness;
  const engine = snap?.engine;
  const engineSetup = snap?.engine_setup;
  const ffmpegSetup = snap?.ffmpeg_setup;
  const engineBusy = engineSetup?.state === 'downloading' || engineSetup?.state === 'extracting';
  const ffmpegBusy = ffmpegSetup?.state === 'downloading' || ffmpegSetup?.state === 'extracting';
  const gpus = snap?.gpu.gpus ?? [];
  const installedModels = (catalog?.models ?? []).filter((m) => m.installed);

  const root = trimV1(snapshot.local_base_url ?? '');
  const lanRoot = snapshot.lan_base_url ? trimV1(snapshot.lan_base_url) : '';
  const remoteRoot = snapshot.remote_base_url ? trimV1(snapshot.remote_base_url) : '';
  const keyDisplay = snapshot.api_key_required ? '<your-api-key>' : 'not-needed';
  const exampleModel = installedModels.find((m) => !m.filename.toLowerCase().includes('relayvsr'))?.filename ?? '<model-file>';
  const exampleJob = `curl -X POST ${root}/v1/media/jobs \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer ${keyDisplay}' \\\n  -d '{"recipe":{"schema":1,"kind":"video","prompt":"a cat walking","model_id":"${exampleModel}","refs":[],"loras":[],"knots":[],"output":{},"quant":{}}}'`;
  const examplePoll = `curl ${root}/v1/media/jobs/<job-id> \\\n  -H 'Authorization: Bearer ${keyDisplay}'`;

  const startEngineInstall = async () => {
    const res = await installMediaEngine();
    if (!res.ok) {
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

  const goModels = () => {
    try {
      localStorage.setItem('finestar.modelsTab', 'media');
    } catch {}
    onGo && onGo('models');
  };

  const enginePct = fmtPct(engineSetup?.downloaded_bytes ?? 0, engineSetup?.total_bytes ?? 0);
  const ffmpegPct = fmtPct(ffmpegSetup?.downloaded_bytes ?? 0, ffmpegSetup?.total_bytes ?? 0);
  const modelInstalled = readiness?.installed_models ?? installedModels.length;
  const modelTotal = readiness?.total_models ?? installedModels.length;
  const tickTotal = Math.min(Math.max(modelTotal, 1), 14);

  const jobProgress = (job: MediaJob): number | null =>
    typeof job.progress === 'number' && (job.status === 'running' || job.status === 'preparing')
      ? Math.round(job.progress * 100)
      : null;

  return (
    <section className="screen" id="screen-studio">
      <div className="pagehead">
        <h1>{lang === 'zh' ? '视图' : 'View'}</h1>
        <span className="tag">MEDIA API · 01</span>
        <span className="sub">{lang === 'zh' ? '视频与图片模型服务 · 通过 API 调用' : 'Video and image model service · call it through the API'}</span>
        <div className="right">
          <div className="seg">
            <button className={tab === 'overview' ? 'on' : ''} onClick={() => setTab('overview')}>总览</button>
            <button className={tab === 'api' ? 'on' : ''} onClick={() => setTab('api')}>接口</button>
            <button className={tab === 'jobs' ? 'on' : ''} onClick={() => setTab('jobs')}>任务</button>
            <button className={tab === 'settings' ? 'on' : ''} onClick={() => setTab('settings')}>设置</button>
          </div>
        </div>
      </div>
      <div className="pagescroll">
        {demo && <div className="banner warn">示例模式不包含视频/图片服务数据。</div>}
        {snap && !snap.platform_supported && <div className="banner err">{snap.platform_detail}</div>}
        {snap && snap.queue_paused && <div className="banner warn">队列已暂停，新任务不会开始。</div>}

        {tab === 'overview' && (
          <div className="st-tab">
            <div className="grid st-grid">
              <div className="panel st-hero">
                <div className="body">
                  <div className={`st-glyph${readiness?.ready ? '' : ' off'}`}>
                    <Ic name="video" size={30} />
                  </div>
                  <div style={{ minWidth: 0 }}>
                    <div className="kicker">MEDIA API SERVICE</div>
                    <div className="state">
                      <span className={`dot${readiness?.ready ? ' on' : ''}`} />
                      <b>{readiness?.ready ? '服务可用' : '服务未就绪'}</b>
                    </div>
                    <div className="desc">
                      {readiness?.ready
                        ? '视频与图片模型服务已就绪，可通过接入地址调用。'
                        : readiness?.env_detail ?? '尚未就绪，请先补齐链路上的运行环境与模型。'}
                    </div>
                  </div>
                </div>
                <div className="foot">
                  <span className={`pill ${snapshot.api_key_required ? 'warn' : 'off'}`}>
                    <Ic name="key" size={11} />
                    {snapshot.api_key_required ? '需要 API Key' : '无需密钥'}
                  </span>
                  <span className={`pill ${readiness?.ready ? 'on' : 'warn'}`}>
                    {readiness?.ready ? 'READY' : 'NOT READY'}
                  </span>
                  <span className="small muted" style={{ marginLeft: 'auto' }}>
                    {installedModels.length} 个模型可用
                  </span>
                </div>
              </div>

              <div className="panel st-access">
                <div className="ph">
                  <h2>接入地址</h2>
                  <span className="en">ENDPOINT</span>
                  <div className="r">
                    <button className="st-iconbtn" onClick={() => onGo && onGo('connect')}>
                      <Ic name="api" size={12} />
                      连接设置
                    </button>
                  </div>
                </div>
                <div className={`st-addr${root ? ' live' : ''}`}>
                  <span className="ico"><Ic name="laptop" size={15} /></span>
                  <span className="k">本机</span>
                  <code>{root || '服务未启动'}</code>
                  {root && <CopyButton lang={lang} onClick={() => onCopy(root)} />}
                </div>
                <div className={`st-addr${lanRoot ? ' live' : ''}`}>
                  <span className="ico"><Ic name="lan" size={15} /></span>
                  <span className="k">局域网</span>
                  <code>{lanRoot || '不可用'}</code>
                  {lanRoot && <CopyButton lang={lang} onClick={() => onCopy(lanRoot)} />}
                </div>
                <div className={`st-addr${remoteRoot ? ' live' : ''}`}>
                  <span className="ico"><Ic name="globe" size={15} /></span>
                  <span className="k">远程</span>
                  <code>{remoteRoot || '未开启'}</code>
                  {remoteRoot && <CopyButton lang={lang} onClick={() => onCopy(remoteRoot)} />}
                </div>
              </div>

              <div className="panel" style={{ gridColumn: 'span 12' }}>
                <div className="ph">
                  <h2>运行链路</h2>
                  <span className="en">PIPELINE</span>
                  <div className="r">
                    <span className="small muted">引擎 → FFmpeg → 模型 → API 服务</span>
                  </div>
                </div>
                <div className="st-flow">
                  <div className={`st-node${readiness?.engine_ready ? ' ok' : ' warn'}`}>
                    <div className="top">
                      <span className="ico"><Ic name="chip" size={16} /></span>
                      <div style={{ minWidth: 0 }}>
                        <div className="ttl">tela 引擎</div>
                        <div className="sub" title={engine?.path ?? engine?.detail ?? undefined}>
                          {readiness?.engine_ready
                            ? `已就绪${engine?.version ? ` · v${engine.version}` : ''}`
                            : engine?.detail ?? '未检测到 tela'}
                        </div>
                      </div>
                    </div>
                    <div className="act">
                      {engineBusy ? (
                        <>
                          <div className="st-prog">
                            <i style={{ width: `${engineSetup?.state === 'extracting' ? 100 : enginePct}%` }} />
                          </div>
                          <span className="st-prog-label">
                            {engineSetup?.state === 'extracting' ? '解压中' : `${enginePct}%`}
                          </span>
                        </>
                      ) : !readiness?.engine_ready ? (
                        <button className="btn amber st-dl" disabled={!snap?.platform_supported} onClick={startEngineInstall}>
                          <Ic name="download" size={14} />
                          下载引擎
                        </button>
                      ) : readiness.engine_update_available ? (
                        <button className="btn amber st-dl" onClick={startEngineInstall}>
                          <Ic name="download" size={14} />
                          更新到 v{readiness.engine_latest_version}
                        </button>
                      ) : (
                        <span className="pill on"><Ic name="check" size={11} />就绪</span>
                      )}
                    </div>
                  </div>

                  <div className={`st-link${readiness?.engine_ready ? ' on' : ''}`}>
                    <Ic name="arrow" size={14} />
                  </div>

                  <div className={`st-node${readiness?.ffmpeg_ready ? ' ok' : ' warn'}`}>
                    <div className="top">
                      <span className="ico"><Ic name="film" size={16} /></span>
                      <div style={{ minWidth: 0 }}>
                        <div className="ttl">FFmpeg</div>
                        <div className="sub" title={readiness?.ffmpeg_detail ?? undefined}>
                          {readiness?.ffmpeg_ready ? '已就绪' : readiness?.ffmpeg_detail ?? '未检测到 FFmpeg'}
                        </div>
                      </div>
                    </div>
                    <div className="act">
                      {ffmpegBusy ? (
                        <>
                          <div className="st-prog">
                            <i style={{ width: `${ffmpegSetup?.state === 'extracting' ? 100 : ffmpegPct}%` }} />
                          </div>
                          <span className="st-prog-label">
                            {ffmpegSetup?.state === 'extracting' ? '解压中' : `${ffmpegPct}%`}
                          </span>
                        </>
                      ) : !readiness?.ffmpeg_ready ? (
                        <button className="btn amber st-dl" disabled={!snap?.platform_supported} onClick={startFfmpegInstall}>
                          <Ic name="download" size={14} />
                          下载 FFmpeg
                        </button>
                      ) : (
                        <span className="pill on"><Ic name="check" size={11} />就绪</span>
                      )}
                    </div>
                  </div>

                  <div className={`st-link${readiness?.ffmpeg_ready ? ' on' : ''}`}>
                    <Ic name="arrow" size={14} />
                  </div>

                  <div className={`st-node${readiness?.models_ready ? ' ok' : ' warn'}`}>
                    <div className="top">
                      <span className="ico"><Ic name="cube" size={16} /></span>
                      <div style={{ minWidth: 0 }}>
                        <div className="ttl">模型</div>
                        <div className="sub">{modelTotal > 0 ? `${modelInstalled}/${modelTotal} 个已安装` : '还没有已安装模型'}</div>
                      </div>
                    </div>
                    <div className="st-ticks" aria-hidden="true">
                      {Array.from({ length: tickTotal }).map((_, i) => (
                        <i key={i} className={i < Math.min(modelInstalled, tickTotal) ? 'on' : ''} />
                      ))}
                    </div>
                    <div className="act">
                      {readiness?.models_ready ? (
                        <button className="st-iconbtn" onClick={goModels}>
                          <Ic name="cube" size={12} />
                          管理模型
                        </button>
                      ) : (
                        <button className="btn amber st-dl" onClick={goModels}>
                          <Ic name="download" size={14} />
                          下载模型
                        </button>
                      )}
                    </div>
                  </div>

                  <div className={`st-link${readiness?.models_ready ? ' on' : ''}`}>
                    <Ic name="arrow" size={14} />
                  </div>

                  <div className={`st-node${readiness?.ready ? ' ok' : ' warn'}`}>
                    <div className="top">
                      <span className="ico"><Ic name="api" size={16} /></span>
                      <div style={{ minWidth: 0 }}>
                        <div className="ttl">API 服务</div>
                        <div className="sub">{readiness?.ready ? root || '本机地址' : '等待运行链路就绪'}</div>
                      </div>
                    </div>
                    <div className="act">
                      <span className={`pill ${readiness?.ready ? 'on' : 'warn'}`}>
                        {readiness?.ready ? '可调用' : '待就绪'}
                      </span>
                      <button className="st-iconbtn" onClick={() => onGo && onGo('connect')}>
                        <Ic name="key" size={12} />
                        连接设置
                      </button>
                    </div>
                  </div>
                </div>
              </div>

              <div className="panel st-models">
                <div className="ph">
                  <h2>可用模型</h2>
                  <span className="en">MODELS</span>
                  <div className="r">
                    <span className="small muted">{installedModels.length} 个</span>
                    <button className="st-iconbtn" onClick={goModels}>
                      <Ic name="cube" size={12} />
                      模型页
                    </button>
                  </div>
                </div>
                {installedModels.length === 0 ? (
                  <div className="st-empty">
                    <span className="ico"><Ic name="cube" size={20} /></span>
                    <div style={{ minWidth: 0 }}>
                      <div style={{ fontSize: 12, color: 'var(--ink)' }}>还没有可用的视频/图片模型</div>
                      <div className="small muted" style={{ marginTop: 3 }}>模型统一下载在“模型”页面的“视频图片类”。</div>
                    </div>
                    <button className="btn amber st-dl" style={{ marginLeft: 'auto' }} onClick={goModels}>
                      <Ic name="download" size={14} />
                      下载模型
                    </button>
                  </div>
                ) : (
                  <div className="st-mlist">
                    {installedModels.map((m) => {
                      const kind = modelKind(m);
                      return (
                        <div key={m.id} className="st-model">
                          <span className="ico"><Ic name={kind.icon} size={14} /></span>
                          <div style={{ flex: 1, minWidth: 0 }}>
                            <div className="nm">{m.display_name}</div>
                            <div className="fn">{kind.label} · {m.filename}</div>
                          </div>
                          <span className="sz">{fmtBytes(m.size_bytes)}</span>
                        </div>
                      );
                    })}
                  </div>
                )}
              </div>

              <div className="panel st-gpu">
                <div className="ph">
                  <h2>显卡</h2>
                  <span className="en">GPU</span>
                  <div className="r">
                    <button className="st-iconbtn" title="重新检测" onClick={() => probeEngine().then(refresh)}>
                      <Ic name="refresh" size={12} />
                    </button>
                    <button className="st-iconbtn" title="运行 doctor" onClick={onDoctor}>
                      <Ic name="pulse" size={12} />
                      doctor
                    </button>
                  </div>
                </div>
                {gpus.length === 0 ? (
                  <div className="st-empty">
                    <span className="ico"><Ic name="gpu" size={20} /></span>
                    <div>
                      <div style={{ fontSize: 12, color: 'var(--ink)' }}>未检测到 NVIDIA 显卡</div>
                      <div className="small muted" style={{ marginTop: 3 }}>可重新检测或运行 doctor 查看原因。</div>
                    </div>
                  </div>
                ) : (
                  gpus.map((g) => {
                    const pct = g.vram_total_mb > 0 ? Math.min(100, Math.round((g.vram_used_mb / g.vram_total_mb) * 100)) : 0;
                    return (
                      <div key={g.index} className="row">
                        <div className="nm">
                          <span className="idx">GPU {g.index}</span>
                          <b title={g.name}>{g.name}</b>
                          <span className="vram">
                            {Math.round(g.vram_used_mb / 1024)}/{Math.round(g.vram_total_mb / 1024)} GB
                          </span>
                        </div>
                        <div className="bar"><i style={{ width: `${pct}%` }} /></div>
                      </div>
                    );
                  })
                )}
                {snap && (
                  <div className="foot">
                    {snap.gpu.mode === 'partition' ? '按卡分工' : '单卡互斥'} · LLM 用 GPU {snap.gpu.llm_device} · 视频/图片用 GPU {snap.gpu.media_device}
                  </div>
                )}
              </div>

              <div className="panel st-queue">
                <div className="ph">
                  <h2>任务队列</h2>
                  <span className="en">QUEUE</span>
                  <div className="r">
                    {snap?.queue_paused ? <span className="pill warn">已暂停</span> : <span className="pill on">运行中</span>}
                  </div>
                </div>
                <div className="st-qnums">
                  <div>
                    <div className="v run">{snap?.counts.running ?? 0}</div>
                    <div className="l">运行中</div>
                  </div>
                  <div>
                    <div className="v">{snap?.counts.queued ?? 0}</div>
                    <div className="l">排队中</div>
                  </div>
                </div>
                <div className="acts">
                  <button
                    className={`btn${snap?.queue_paused ? ' amber' : ' ghost'}`}
                    style={{ fontSize: 11, padding: '5px 9px' }}
                    onClick={() => (snap?.queue_paused ? resumeQueue() : pauseQueue()).then(refresh)}
                  >
                    {snap?.queue_paused ? '恢复队列' : '暂停队列'}
                  </button>
                  <button className="btn ghost" style={{ fontSize: 11, padding: '5px 9px' }} onClick={() => setTab('jobs')}>
                    查看任务
                  </button>
                </div>
              </div>
            </div>
          </div>
        )}

        {tab === 'api' && (
          <div className="st-tab">
            <div className="grid st-grid">
              <div className="panel" style={{ gridColumn: 'span 5' }}>
                <div className="ph">
                  <h2>API 端点</h2>
                  <span className="en">ROUTES</span>
                  <div className="r">
                    <span className={`pill ${snapshot.api_key_required ? 'warn' : 'off'}`}>
                      <Ic name="key" size={11} />
                      {snapshot.api_key_required ? '需要 API Key' : '无需密钥'}
                    </span>
                  </div>
                </div>
                <div className="st-eplist">
                  {ENDPOINTS.map((ep) => (
                    <div key={`${ep.method} ${ep.path}`} className="st-ep">
                      <span className={`st-m ${ep.method === 'GET' ? 'get' : 'post'}`}>{ep.method}</span>
                      <div style={{ minWidth: 0 }}>
                        <code>{ep.path}</code>
                        <span>{ep.desc}</span>
                      </div>
                    </div>
                  ))}
                </div>
                <div className="listfoot" style={{ borderTop: '1px solid var(--line-soft)' }}>
                  <Ic name="key" size={12} />
                  {snapshot.api_key_required
                    ? '鉴权：Authorization: Bearer <API Key> 或 x-api-key'
                    : '当前无需密钥，可直接调用。'}
                </div>
              </div>

              <div className="panel" style={{ gridColumn: 'span 7' }}>
                <div className="ph">
                  <h2>调用示例</h2>
                  <span className="en">CURL</span>
                  <div className="r">
                    <span className="small muted">{root || '服务未启动'}</span>
                  </div>
                </div>
                <div className="small muted" style={{ padding: '9px 12px 0', fontFamily: 'var(--mono)', letterSpacing: '.04em' }}>
                  提交任务
                </div>
                <div className="codeblock">
                  {exampleJob}
                  <CopyButton lang={lang} className="btn ghost cpbtn cp" onClick={() => onCopy(exampleJob)} />
                </div>
                <div className="small muted" style={{ padding: '2px 12px 0', fontFamily: 'var(--mono)', letterSpacing: '.04em' }}>
                  查询任务
                </div>
                <div className="codeblock">
                  {examplePoll}
                  <CopyButton lang={lang} className="btn ghost cpbtn cp" onClick={() => onCopy(examplePoll)} />
                </div>
              </div>
            </div>
          </div>
        )}

        {tab === 'jobs' && (
          <div className="st-tab">
            <div className="grid st-grid" style={{ flex: 1, minHeight: 0 }}>
              <div className="panel st-jobs">
                <div className="ph">
                  <h2>任务队列</h2>
                  <span className="en">QUEUE</span>
                  <div className="r">
                    <span className="small muted">运行 {snap?.counts.running ?? 0} · 排队 {snap?.counts.queued ?? 0}</span>
                    <button
                      className={`btn${snap?.queue_paused ? ' amber' : ' ghost'}`}
                      style={{ fontSize: 11, padding: '3px 8px' }}
                      onClick={() => (snap?.queue_paused ? resumeQueue() : pauseQueue()).then(refresh)}
                    >
                      {snap?.queue_paused ? '恢复队列' : '暂停队列'}
                    </button>
                    <button className="btn ghost" style={{ fontSize: 11, padding: '3px 8px' }} onClick={refresh}>刷新</button>
                  </div>
                </div>
                {jobs.length === 0 ? (
                  <div className="st-empty">
                    <span className="ico"><Ic name="queue" size={20} /></span>
                    <div>
                      <div style={{ fontSize: 12, color: 'var(--ink)' }}>还没有任务</div>
                      <div className="small muted" style={{ marginTop: 3 }}>通过 API 提交的任务会显示在这里。</div>
                    </div>
                  </div>
                ) : (
                  <div className="tablewrap">
                    <table className="table">
                      <thead>
                        <tr>
                          <th>任务</th>
                          <th style={{ width: 70 }}>类型</th>
                          <th style={{ width: 190 }}>状态</th>
                          <th style={{ width: 86 }}>进度</th>
                          <th style={{ width: 70 }}>来源</th>
                          <th style={{ width: 160 }}>创建时间</th>
                          <th style={{ width: 126 }}>操作</th>
                        </tr>
                      </thead>
                      <tbody>
                        {jobs.map((job) => {
                          const pct = jobProgress(job);
                          return (
                            <tr key={job.id}>
                              <td className="n">{job.id}</td>
                              <td>{job.kind}</td>
                              <td style={{ color: job.status === 'failed' ? 'var(--err)' : job.status === 'succeeded' ? 'var(--ok)' : 'var(--warn)' }}>
                                {statusText(job)}
                              </td>
                              <td className="n">
                                {pct !== null ? (
                                  <>
                                    {pct}%
                                    <div className="st-miniprog"><i style={{ width: `${pct}%` }} /></div>
                                  </>
                                ) : '—'}
                              </td>
                              <td className="n">{job.source === 'local' ? '本机' : job.source}</td>
                              <td className="n">{fmtTime(job.created_at)}</td>
                              <td>
                                <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap', alignItems: 'center' }}>
                                  {(job.status === 'queued' || job.status === 'running' || job.status === 'preparing' || job.status === 'finishing') && (
                                    <button className="st-iconbtn" onClick={() => cancelMediaJob(job.id).then(refresh)}>取消</button>
                                  )}
                                  {(job.status === 'failed' || job.status === 'canceled' || job.status === 'interrupted') && (
                                    <button className="st-iconbtn" onClick={() => retryMediaJob(job.id).then(refresh)}>重试</button>
                                  )}
                                  <button
                                    className="st-iconbtn"
                                    onClick={() => setDetailJob(detailJob?.id === job.id ? null : job)}
                                  >
                                    详情
                                  </button>
                                </div>
                              </td>
                            </tr>
                          );
                        })}
                      </tbody>
                    </table>
                  </div>
                )}
                {detailJob && (
                  <div className="st-jobdetail">
                    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 6 }}>
                      <b style={{ fontSize: 12 }}>任务 {detailJob.id}</b>
                      <button className="st-iconbtn" onClick={() => setDetailJob(null)}>关闭</button>
                    </div>
                    {detailJob.error_code && (
                      <div className="small" style={{ color: 'var(--err)', marginBottom: 6, wordBreak: 'break-all' }}>
                        {detailJob.error_code}: {detailJob.error_detail}
                      </div>
                    )}
                    <pre style={{ fontSize: 11, color: 'var(--ink-2)', whiteSpace: 'pre-wrap', wordBreak: 'break-all', background: '#0D0E0F', border: '1px solid #26282B', padding: 10 }}>
                      {detailJob.argv_json ?? detailJob.recipe_json}
                    </pre>
                  </div>
                )}
              </div>
            </div>
          </div>
        )}

        {tab === 'settings' && (
          <div className="st-tab">
            <div className="grid st-grid">
              <div className="panel" style={{ gridColumn: 'span 7' }}>
                <div className="ph">
                  <h2>运行环境设置</h2>
                  <span className="en">RUNTIME</span>
                  <div className="r">
                    <span className="small muted">
                      {engine?.available ? `tela ${engine.version ?? ''}` : engine?.detail ?? '未检测到 tela'}
                    </span>
                  </div>
                </div>
                {engineBusy && (
                  <div className="pb" style={{ borderBottom: '1px solid var(--line-soft)', paddingBottom: 8 }}>
                    <div className="small" style={{ marginBottom: 5 }}>
                      {engineSetup?.state === 'extracting' ? '正在解压引擎…' : `正在下载 v${engineSetup?.version} · ${enginePct}%`}
                    </div>
                    <div className="st-prog" style={{ height: 6 }}>
                      <i style={{ width: `${engineSetup?.state === 'extracting' ? 100 : enginePct}%` }} />
                    </div>
                    {engineSetup?.message && <div className="small muted" style={{ marginTop: 4 }}>{engineSetup.message}</div>}
                  </div>
                )}
                {engineSetup?.state === 'failed' && engineSetup.message && (
                  <div className="banner err" style={{ margin: '8px 12px 0' }}>引擎安装失败：{engineSetup.message}</div>
                )}
                {ffmpegBusy && (
                  <div className="pb" style={{ borderBottom: '1px solid var(--line-soft)', paddingBottom: 8 }}>
                    <div className="small" style={{ marginBottom: 5 }}>
                      {ffmpegSetup?.state === 'extracting' ? '正在解压 FFmpeg…' : `正在下载 FFmpeg · ${ffmpegPct}%`}
                    </div>
                    <div className="st-prog" style={{ height: 6 }}>
                      <i style={{ width: `${ffmpegSetup?.state === 'extracting' ? 100 : ffmpegPct}%` }} />
                    </div>
                  </div>
                )}
                {ffmpegSetup?.state === 'failed' && ffmpegSetup.message && (
                  <div className="banner err" style={{ margin: '8px 12px 0' }}>FFmpeg 安装失败：{ffmpegSetup.message}</div>
                )}
                {engineForm ? (
                  <>
                    <div className="formgrid" style={{ gridTemplateColumns: 'repeat(2, minmax(0, 1fr))' }}>
                      <div className="field" style={{ gridColumn: '1 / -1' }}>
                        <label>tela 可执行文件（名称或绝对路径）</label>
                        <input
                          type="text"
                          value={engineForm.tela_bin}
                          onChange={(e) => setEngineForm({ ...engineForm, tela_bin: e.target.value })}
                        />
                      </div>
                      <div className="field">
                        <label>模型目录（TELA_MODELS，留空自动）</label>
                        <div style={{ display: 'flex', gap: 6 }}>
                          <input
                            type="text"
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
                      <div className="field">
                        <label>FFmpeg 目录（可选）</label>
                        <input
                          type="text"
                          value={engineForm.ffmpeg_dir}
                          onChange={(e) => setEngineForm({ ...engineForm, ffmpeg_dir: e.target.value })}
                        />
                      </div>
                      <div className="field">
                        <label>显卡模式</label>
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
                      <div className="field">
                        <label>视频/图片 GPU（留空自动）</label>
                        <input
                          type="text"
                          value={engineForm.gpu_device}
                          onChange={(e) => setEngineForm({ ...engineForm, gpu_device: e.target.value })}
                          placeholder="0"
                        />
                      </div>
                    </div>
                    <div className="pb" style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap', paddingTop: 0 }}>
                      <label style={{ display: 'flex', alignItems: 'center', gap: 6, fontSize: 12 }}>
                        <input
                          type="checkbox"
                          checked={engineForm.auto_yield}
                          onChange={(e) => setEngineForm({ ...engineForm, auto_yield: e.target.checked })}
                        />
                        自动互让（对方空闲时）
                      </label>
                      <button className="btn amber" style={{ marginLeft: 'auto' }} onClick={saveEngineForm}>保存</button>
                    </div>
                  </>
                ) : (
                  <div className="pb small muted">{demo ? '示例模式不可读取配置。' : '读取配置中…'}</div>
                )}
              </div>

              <div className="panel" style={{ gridColumn: 'span 5' }}>
                <div className="ph">
                  <h2>运行信息</h2>
                  <span className="en">INFO</span>
                  <div className="r">
                    <button className="st-iconbtn" onClick={() => probeEngine().then(refresh)}>
                      <Ic name="refresh" size={12} />
                      重新检测
                    </button>
                    <button className="st-iconbtn" onClick={onDoctor}>
                      <Ic name="pulse" size={12} />
                      doctor
                    </button>
                  </div>
                </div>
                <div>
                  <div className="kv">
                    <span className="k">引擎路径</span>
                    <span className="v">{engine?.path ?? engine?.detail ?? '未检测'}</span>
                  </div>
                  <div className="kv">
                    <span className="k">doctor</span>
                    <span className={`v${snap?.doctor_ok ? ' live' : ''}`}>
                      {snap?.doctor_ok == null ? '未运行' : snap.doctor_ok ? '通过' : '未通过'}
                    </span>
                  </div>
                  <div className="kv">
                    <span className="k">显卡模式</span>
                    <span className="v">
                      {snap?.gpu.mode === 'partition' ? '按卡分工' : '单卡互斥'} · LLM GPU {snap?.gpu.llm_device ?? 0} · 视频/图片 GPU {snap?.gpu.media_device ?? 0}
                    </span>
                  </div>
                  <div className="kv">
                    <span className="k">模型目录</span>
                    <span className="v">{snap?.models_dir ?? '—'}</span>
                  </div>
                  <div className="kv">
                    <span className="k">输出目录</span>
                    <span className="v">{snap?.output_dir ?? '—'}</span>
                  </div>
                </div>
              </div>
            </div>
          </div>
        )}
      </div>
    </section>
  );
}
