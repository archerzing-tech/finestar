import { useEffect, useState } from 'react';
import { translate, type I18nKey } from './i18n';
import { fetchInstallProgress, type InstallProgress, type InstallProgressMap } from './api';
import type { Lang } from './types';

const EMPTY: InstallProgressMap = { tailscale: null, strata: null, llamacpp: null };
let current: InstallProgressMap = EMPTY;
const listeners = new Set<() => void>();
let timer: number | null = null;
let seq = 0;
let appliedSeq = 0;

export function isInstallActive(p: InstallProgress | null | undefined): boolean {
  return !!p && (p.phase === 'resolving' || p.phase === 'downloading' || p.phase === 'installing');
}

function hasActive(map: InstallProgressMap): boolean {
  return isInstallActive(map.tailscale) || isInstallActive(map.strata) || isInstallActive(map.llamacpp);
}

function emit() {
  for (const listener of listeners) listener();
}

function schedule() {
  if (timer !== null) {
    window.clearTimeout(timer);
    timer = null;
  }
  if (listeners.size === 0) return;
  const delay = hasActive(current) ? 400 : 1200;
  timer = window.setTimeout(() => {
    timer = null;
    void refreshInstallProgress();
  }, delay);
}

/**
 * Fetch install progress once and reschedule polling. Shared by the whole app so a
 * Tailscale / Strata download keeps polling (and keeps its UI state) across page switches.
 */
export async function refreshInstallProgress(): Promise<InstallProgressMap> {
  if (timer !== null) {
    window.clearTimeout(timer);
    timer = null;
  }
  const mySeq = ++seq;
  const next = await fetchInstallProgress();
  if (next && mySeq > appliedSeq) {
    appliedSeq = mySeq;
    current = next;
    emit();
  }
  if (mySeq === seq) schedule();
  return current;
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener);
  if (listeners.size === 1) {
    void refreshInstallProgress();
  } else {
    listener();
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      if (timer !== null) {
        window.clearTimeout(timer);
        timer = null;
      }
      seq += 1;
    }
  };
}

/** Shared Tailscale / Strata install state; persists while any page component unmounts. */
export function useInstallProgressMap(): InstallProgressMap {
  const [map, setMap] = useState<InstallProgressMap>(current);
  useEffect(() => {
    const listener = () => setMap(current);
    const unsubscribe = subscribe(listener);
    listener();
    return unsubscribe;
  }, []);
  return map;
}

function fmtSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return '0 B';
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${Math.round(bytes)} B`;
}

interface Props {
  component: 'tailscale' | 'strata' | 'llamacpp';
  progress: InstallProgressMap | null;
  lang: Lang;
}

/**
 * Live progress bar for a Tailscale / Strata download or update:
 * phase, percentage, downloaded / total bytes, speed and destination file.
 */
export default function InstallProgressBar({ component, progress, lang }: Props) {
  const p = progress?.[component] ?? null;
  if (!p) return null;
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const phaseKey: I18nKey | null =
    p.phase === 'resolving'
      ? 'prog.resolving'
      : p.phase === 'downloading'
        ? 'prog.downloading'
        : p.phase === 'installing'
          ? 'prog.installing'
          : null;
  if (!phaseKey) return null;

  const downloading = p.phase === 'downloading';
  const pct = p.percent === null ? null : Math.max(0, Math.min(100, p.percent));
  const speed = p.speed_bps > 0 ? `${fmtSize(p.speed_bps)}/s` : '';
  const amount = p.total
    ? t('prog.downloaded', { done: fmtSize(p.downloaded), total: fmtSize(p.total) })
    : fmtSize(p.downloaded);

  return (
    <div className="prog" role="status" aria-live="polite">
      <div className="proghead">
        <span className="phase">{t(phaseKey)}</span>
        {!downloading && p.message && <span className="msg">{p.message}</span>}
        {downloading && pct !== null && <span className="pct">{pct.toFixed(1)}%</span>}
        {downloading && pct === null && <span className="pct">{amount}</span>}
      </div>
      {downloading && (
        <>
          <div className="track">
            <i style={{ width: `${pct ?? 0}%` }} />
          </div>
          <div className="meta">
            <span>{amount}</span>
            {speed && <span>{speed}</span>}
            {p.dest && (
              <span className="dest" title={p.dest}>
                {t('prog.dest', { path: p.dest })}
              </span>
            )}
          </div>
        </>
      )}
    </div>
  );
}
