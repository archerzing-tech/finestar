import { useEffect, useRef, useState } from 'react';
import { translate, type I18nKey } from './i18n';
import {
  applyAppUpdate,
  checkAppUpdate,
  fetchAppUpdateProgress,
  fetchDownloads,
  pauseDownload,
  pauseInstall,
  resumeInstall,
  startDownload,
  type AppUpdateInfo,
  type AppUpdateProgress,
  type DownloadJob,
  type InstallProgress,
  type InstallProgressMap,
} from './api';
import { fetchMediaSnapshot, type MediaSnapshot } from './mediaApi';
import type { Lang } from './types';

interface Props {
  lang: Lang;
  progress: InstallProgressMap;
  active: boolean;
  appUpdate: AppUpdateInfo | null;
  onAppUpdate: (info: AppUpdateInfo | null) => void;
  onToast: (msg: string) => void;
}

interface DownloadItem {
  key: string;
  title: string;
  subtitle: string;
  percent: number | null;
  downloaded: number;
  total: number | null;
  speed: number;
  etaSecs: number | null;
  paused: boolean;
  pausable: boolean;
  active: boolean;
  onPause: (() => Promise<void>) | null;
  onResume: (() => Promise<void>) | null;
  stateKey: I18nKey;
}

const COMPONENT_NAMES: Record<string, string> = {
  tailscale: 'Tailscale',
  strata: 'Strata',
  llamacpp: 'llama.cpp',
};

function fmtBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B';
  const gb = bytes / 1_073_741_824;
  if (gb >= 1) return `${gb.toFixed(2)} GB`;
  const mb = bytes / 1_048_576;
  if (mb >= 1) return `${mb.toFixed(1)} MB`;
  const kb = bytes / 1024;
  return `${kb.toFixed(0)} KB`;
}

function fmtSpeed(bps: number): string {
  if (!bps || bps <= 0) return '';
  return `${fmtBytes(bps)}/s`;
}

function fmtEta(secs: number, lang: Lang): string {
  if (!secs || secs <= 0) return '';
  const m = Math.floor(secs / 60);
  const s = Math.round(secs % 60);
  if (m >= 60) {
    const h = Math.floor(m / 60);
    const rm = m % 60;
    return lang === 'zh' ? `${h} 小时 ${rm} 分` : `${h}h ${rm}m`;
  }
  if (m > 0) return lang === 'zh' ? `${m} 分 ${s} 秒` : `${m}m ${s}s`;
  return lang === 'zh' ? `${s} 秒` : `${s}s`;
}

function installPhaseKey(p: InstallProgress): I18nKey {
  if (p.paused) return 'mod.paused';
  if (p.phase === 'resolving') return 'prog.resolving';
  if (p.phase === 'installing') return 'prog.installing';
  return 'mod.downloading';
}

function modelStateKey(job: DownloadJob): I18nKey {
  switch (job.state) {
    case 'queued':
      return 'mod.queued';
    case 'paused':
      return 'mod.paused';
    case 'verifying':
      return 'mod.verifying';
    case 'installing':
      return 'mod.dlInstalling';
    default:
      return 'mod.downloading';
  }
}

function isInstallOngoing(p: InstallProgress | null | undefined): p is InstallProgress {
  return !!p && (p.phase === 'resolving' || p.phase === 'downloading' || p.phase === 'installing');
}

function isJobVisible(job: DownloadJob): boolean {
  return (
    job.state === 'queued' ||
    job.state === 'downloading' ||
    job.state === 'paused' ||
    job.state === 'verifying' ||
    job.state === 'installing'
  );
}

function useDownloadJobs(active: boolean): DownloadJob[] {
  const [jobs, setJobs] = useState<DownloadJob[]>([]);
  useEffect(() => {
    if (!active) {
      setJobs([]);
      return;
    }
    let alive = true;
    const tick = async () => {
      const list = await fetchDownloads();
      if (alive && list) setJobs(list);
    };
    void tick();
    const timer = window.setInterval(tick, 1000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [active]);
  return jobs;
}

function useMediaSnapshot(active: boolean): MediaSnapshot | null {
  const [snap, setSnap] = useState<MediaSnapshot | null>(null);
  useEffect(() => {
    if (!active) return;
    let alive = true;
    const tick = async () => {
      const m = await fetchMediaSnapshot();
      if (alive && m) setSnap(m);
    };
    void tick();
    const timer = window.setInterval(tick, 1500);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [active]);
  return snap;
}

function closeForUpdate() {
  const tauri = (window as unknown as { __TAURI__?: { window?: { getCurrentWindow?: () => { close: () => void } } } }).__TAURI__;
  const win = tauri?.window?.getCurrentWindow?.();
  if (win) win.close();
  else window.close();
}

export default function DownloadCenter({ lang, progress, active, appUpdate, onAppUpdate, onToast }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [open, setOpen] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const [updProgress, setUpdProgress] = useState<AppUpdateProgress | null>(null);
  const [updBusy, setUpdBusy] = useState(false);
  const closeRef = useRef(false);
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const jobs = useDownloadJobs(active);
  const mediaSnap = useMediaSnapshot(active);

  // App update progress is polled even when the panel is closed. This keeps
  // the header button in sync and lets the app restart as soon as an update
  // started from Settings is ready.
  useEffect(() => {
    if (!active) return;
    let alive = true;
    const tick = async () => {
      const p = await fetchAppUpdateProgress();
      if (!alive || !p) return;
      if (p.phase !== 'idle') setUpdProgress(p);
      if (p.phase === 'failed') setUpdBusy(false);
      if (p.phase === 'ready' && !closeRef.current) {
        closeRef.current = true;
        setUpdBusy(false);
        window.setTimeout(closeForUpdate, 700);
      }
    };
    void tick();
    const timer = window.setInterval(tick, open || updBusy ? 1000 : 2500);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [active, open, updBusy]);

  useEffect(() => {
    if (!open || !active) return;
    checkAppUpdate().then((info) => {
      if (info) onAppUpdate(info);
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, active]);

  const startAppUpdate = async () => {
    if (updBusy) return;
    closeRef.current = false;
    setUpdBusy(true);
    setUpdProgress({ phase: 'downloading', downloaded: 0, total: appUpdate?.asset_size ?? null, error: null });
    const res = await applyAppUpdate();
    if (!res.ok) {
      setUpdBusy(false);
      setUpdProgress({ phase: 'failed', downloaded: 0, total: null, error: res.error ?? null });
      onToast(`${t('upd.failed')}${res.error ? `${lang === 'zh' ? '：' : ': '}${res.error}` : ''}`);
    }
  };

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('mousedown', onDown);
    return () => document.removeEventListener('mousedown', onDown);
  }, [open]);

  const items: DownloadItem[] = [];

  (['strata', 'llamacpp', 'tailscale'] as const).forEach((component) => {
    const p = progress[component];
    if (!isInstallOngoing(p)) return;
    const key = `install:${component}`;
    const paused = p.paused;
    const percent = p.percent === null ? null : Math.max(0, Math.min(100, p.percent));
    items.push({
      key,
      title: COMPONENT_NAMES[component] ?? component,
      subtitle: p.message || (p.phase === 'downloading' ? t('prog.downloading') : t(installPhaseKey(p))),
      percent,
      downloaded: p.downloaded,
      total: p.total,
      speed: p.speed_bps,
      etaSecs: null,
      paused,
      pausable: p.phase === 'downloading' && p.pausable,
      active: !paused,
      onPause: p.phase === 'downloading' && p.pausable
        ? async () => {
            setBusyKey(key);
            const res = await pauseInstall(component);
            setBusyKey(null);
            if (!res.ok && res.error) onToast(`${t('mod.pauseFailed')}${lang === 'zh' ? '：' : ': '}${res.error}`);
          }
        : null,
      onResume: paused
        ? async () => {
            setBusyKey(key);
            const res = await resumeInstall(component);
            setBusyKey(null);
            if (!res.ok && res.error) onToast(`${t('mod.pauseFailed')}${lang === 'zh' ? '：' : ': '}${res.error}`);
          }
        : null,
      stateKey: installPhaseKey(p),
    });
  });

  ([
    { key: 'media:engine', setup: mediaSnap?.engine_setup, title: t('vboard.tela'), downloading: t('vset.engineDownloading') },
    { key: 'media:ffmpeg', setup: mediaSnap?.ffmpeg_setup, title: t('vboard.ffmpeg'), downloading: t('vset.ffmpegDownloading') },
  ]).forEach(({ key, setup, title, downloading }) => {
    if (!setup || (setup.state !== 'downloading' && setup.state !== 'extracting')) return;
    const extracting = setup.state === 'extracting';
    const percent = setup.total_bytes > 0
      ? Math.max(0, Math.min(100, (setup.downloaded_bytes / setup.total_bytes) * 100))
      : null;
    items.push({
      key,
      title,
      subtitle: setup.message || downloading,
      percent: extracting ? null : percent,
      downloaded: setup.downloaded_bytes,
      total: setup.total_bytes > 0 ? setup.total_bytes : null,
      speed: 0,
      etaSecs: null,
      paused: false,
      pausable: false,
      active: true,
      onPause: null,
      onResume: null,
      stateKey: extracting ? 'prog.installing' : 'mod.downloading',
    });
  });

  jobs.filter(isJobVisible).forEach((job) => {
    const key = `model:${job.id}`;
    const paused = job.state === 'paused';
    const percent = job.total_bytes > 0
      ? Math.max(0, Math.min(100, (job.downloaded_bytes / job.total_bytes) * 100))
      : null;
    const pausable = job.state === 'downloading' || job.state === 'queued';
    items.push({
      key,
      title: job.display_name || job.file_name || job.id,
      subtitle: job.file_name && job.file_name !== job.display_name ? job.file_name : t(modelStateKey(job)),
      percent,
      downloaded: job.downloaded_bytes,
      total: job.total_bytes > 0 ? job.total_bytes : null,
      speed: job.speed_bps,
      etaSecs: job.eta_secs,
      paused,
      pausable,
      active: !paused,
      onPause: pausable
        ? async () => {
            setBusyKey(key);
            const res = await pauseDownload(job.id);
            setBusyKey(null);
            if (!res.ok && res.error) onToast(`${t('mod.pauseFailed')}${lang === 'zh' ? '：' : ': '}${res.error}`);
          }
        : null,
      onResume: paused
        ? async () => {
            setBusyKey(key);
            const res = await startDownload(job.id);
            setBusyKey(null);
            if (!res.ok && res.error) onToast(`${t('mod.downloadFailed')}${lang === 'zh' ? '：' : ': '}${res.error}`);
          }
        : null,
      stateKey: modelStateKey(job),
    });
  });

  const anyActive = items.some((i) => i.active);
  const updPhase = updProgress?.phase ?? 'idle';
  const updActive = updPhase === 'downloading' || updPhase === 'extracting';
  const showAppCard = !!appUpdate?.available || (updProgress !== null && updPhase !== 'idle');
  const updPct = updProgress && updProgress.total && updProgress.total > 0
    ? Math.max(0, Math.min(100, (updProgress.downloaded / updProgress.total) * 100))
    : null;
  const totalCount = items.length + (showAppCard ? 1 : 0);

  return (
    <div className="dlwrap" ref={wrapRef}>
      <button
        className={`dl-btn${anyActive || updActive ? ' live' : ''}${totalCount > 0 ? ' has' : ''}${appUpdate?.available ? ' has-update' : ''}`}
        onClick={() => setOpen((v) => !v)}
        aria-label={t('dl.title')}
        title={appUpdate?.available ? `${t('dl.title')} · ${t('upd.available', { latest: appUpdate.latest_version ?? '' })}` : t('dl.title')}
      >
        <svg width="15" height="15" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
          <path d="M10 3v9" />
          <path d="M6.2 8.6 10 12.4l3.8-3.8" />
          <path d="M3.5 15.8h13" />
        </svg>
        {totalCount > 0 && <span className="dl-count">{totalCount}</span>}
        {appUpdate?.available && !updActive && <i className="dl-dot" />}
        {(anyActive || updActive) && <i className="dl-breath" />}
      </button>
      {open && (
        <div className="dl-pop" role="dialog" aria-label={t('dl.title')}>
          <div className="dl-pop-hd">
            <b>{t('dl.title')}</b>
            <span>{totalCount > 0 ? t('dl.count', { n: totalCount }) : ''}</span>
          </div>
          {totalCount === 0 ? (
            <div className="dl-empty">{t('dl.empty')}</div>
          ) : (
            <div className="dl-list">
              {showAppCard && (
                <div className="dl-card dl-card-app">
                  <div className="dl-card-top">
                    <b>{t('upd.appTitle')}</b>
                    <span className={`dl-state${updPhase === 'failed' ? ' paused' : ''}`}>
                      {updPhase === 'downloading'
                        ? `${t('prog.downloading')}${updPct !== null ? ` · ${Math.round(updPct)}%` : ''}`
                        : updPhase === 'extracting'
                          ? t('upd.extracting')
                          : updPhase === 'ready'
                            ? t('upd.ready')
                            : updPhase === 'failed'
                              ? t('upd.failed')
                              : appUpdate?.latest_version
                                ? `v${appUpdate.latest_version}`
                                : ''}
                    </span>
                  </div>
                  <div className="dl-sub">
                    FineStar {appUpdate?.current_version ?? ''}
                    {appUpdate?.latest_version ? ` → ${appUpdate.latest_version}` : ''}
                  </div>
                  {(updPhase === 'downloading' || updPhase === 'extracting') && (
                    <div className={`dl-bar${updPhase === 'downloading' && updPct === null ? ' indet' : updPhase === 'extracting' ? ' indet' : ''}`}>
                      <i style={updPhase === 'downloading' && updPct !== null ? { width: `${updPct}%` } : undefined} />
                    </div>
                  )}
                  {updPhase === 'failed' && updProgress?.error && (
                    <div className="dl-sub" style={{ color: '#E08A78' }} title={updProgress.error}>{updProgress.error}</div>
                  )}
                  {updPhase === 'downloading' && (
                    <div className="dl-meta">
                      <span>
                        {updProgress?.total
                          ? t('prog.downloaded', { done: fmtBytes(updProgress?.downloaded ?? 0), total: fmtBytes(updProgress.total) })
                          : fmtBytes(updProgress?.downloaded ?? 0)}
                      </span>
                    </div>
                  )}
                  {!updActive && updPhase !== 'ready' && (appUpdate?.available || updPhase === 'failed') && (
                    <div className="dl-meta">
                      <span>{t('upd.installNote')}</span>
                      <span className="dl-actions">
                        <button className="btn amber" disabled={updBusy} onClick={() => void startAppUpdate()}>
                          {updPhase === 'failed' ? t('upd.retry') : t('upd.install')}
                        </button>
                      </span>
                    </div>
                  )}
                </div>
              )}
              {items.map((item) => {
                const pct = item.percent;
                return (
                  <div className="dl-card" key={item.key}>
                    <div className="dl-card-top">
                      <b title={item.title}>{item.title}</b>
                      <span className={`dl-state${item.paused ? ' paused' : ''}`}>
                        {t(item.stateKey)}
                        {pct !== null ? ` · ${Math.round(pct)}%` : ''}
                      </span>
                    </div>
                    <div className="dl-sub" title={item.subtitle}>{item.subtitle}</div>
                    <div className={`dl-bar${pct === null ? ' indet' : ''}`}>
                      <i style={pct !== null ? { width: `${pct}%` } : undefined} />
                    </div>
                    <div className="dl-meta">
                      <span>
                        {item.total !== null
                          ? t('prog.downloaded', { done: fmtBytes(item.downloaded), total: fmtBytes(item.total) })
                          : fmtBytes(item.downloaded)}
                        {item.speed > 0 && !item.paused ? ` · ${fmtSpeed(item.speed)}` : ''}
                        {item.etaSecs && item.etaSecs > 0 && !item.paused
                          ? ` · ${t('dl.eta', { eta: fmtEta(item.etaSecs, lang) })}`
                          : ''}
                      </span>
                      <span className="dl-actions">
                        {item.onPause && (
                          <button
                            className="btn ghost"
                            disabled={busyKey === item.key}
                            onClick={() => void item.onPause?.()}
                          >
                            {t('mod.pause')}
                          </button>
                        )}
                        {item.onResume && (
                          <button
                            className="btn amber"
                            disabled={busyKey === item.key}
                            onClick={() => void item.onResume?.()}
                          >
                            {t('mod.resume')}
                          </button>
                        )}
                      </span>
                    </div>
                  </div>
                );
              })}
            </div>
          )}
        </div>
      )}
    </div>
  );
}
