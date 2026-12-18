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

  const pct = p.percent === null ? null : Math.max(0, Math.min(100, p.percent));
  if (p.phase === 'downloading' && pct !== null) {
    return <span className="instpct" role="status" aria-live="polite">{Math.round(pct)}%</span>;
  }
  return <span className="instpct" role="status" aria-live="polite">{t(phaseKey)}</span>;
}
