import { useEffect, useRef, useState } from 'react';
import { translate, type I18nKey } from './i18n';
import {
  fetchDownloads,
  pauseDownload,
  pauseInstall,
  resumeInstall,
  startDownload,
  type DownloadJob,
  type InstallProgress,
  type InstallProgressMap,
} from './api';
import type { Lang } from './types';

interface Props {
  lang: Lang;
  progress: InstallProgressMap;
  active: boolean;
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

export default function DownloadCenter({ lang, progress, active, onToast }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [open, setOpen] = useState(false);
  const [busyKey, setBusyKey] = useState<string | null>(null);
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const jobs = useDownloadJobs(active);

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

  return (
    <div className="dlwrap" ref={wrapRef}>
      <button
        className={`dl-btn${anyActive ? ' live' : ''}${items.length > 0 ? ' has' : ''}`}
        onClick={() => setOpen((v) => !v)}
        aria-label={t('dl.title')}
        title={t('dl.title')}
      >
        <svg width="15" height="15" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.5" aria-hidden="true">
          <path d="M10 3v9" />
          <path d="M6.2 8.6 10 12.4l3.8-3.8" />
          <path d="M3.5 15.8h13" />
        </svg>
        {items.length > 0 && <span className="dl-count">{items.length}</span>}
        {anyActive && <i className="dl-breath" />}
      </button>
      {open && (
        <div className="dl-pop" role="dialog" aria-label={t('dl.title')}>
          <div className="dl-pop-hd">
            <b>{t('dl.title')}</b>
            <span>{items.length > 0 ? t('dl.count', { n: items.length }) : ''}</span>
          </div>
          {items.length === 0 ? (
            <div className="dl-empty">{t('dl.empty')}</div>
          ) : (
            <div className="dl-list">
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
