import { useCallback, useEffect, useRef, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import {
  cancelDownload,
  fetchCatalog,
  fetchConfig,
  fetchModels,
  pauseDownload,
  saveConfig,
  selectModel,
  startDownload,
  type CatalogItem,
  type CatalogView,
  type DownloadState,
  type LocalModel,
  type ModelScan,
  type StrataCatalogItem,
} from '../api';
import ConfirmDialog from '../ConfirmDialog';
import CopyButton from '../CopyButton';
import type { Domain, Lang, Page, ServiceSnapshot } from '../types';
import {
  downloadMediaBundle,
  downloadMediaModels,
  fetchMediaCatalog,
  fetchMediaSnapshot,
  type MediaBundleStatus,
  type MediaCatalog,
  type MediaModelView,
  type MediaSnapshot,
} from '../mediaApi';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  domain: Domain;
  demo: boolean;
  onCopy: (value: string) => void;
  onToast: (msg: string) => void;
  onSnapshot: (s: ServiceSnapshot) => void;
  onGo: (page: Page) => void;
}

function fmtBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '—';
  const gb = bytes / 1_073_741_824;
  if (gb >= 1) return `${gb.toFixed(1)} GB`;
  const mb = bytes / 1_048_576;
  return `${mb.toFixed(1)} MB`;
}

function statusOf(model: LocalModel): { key: I18nKey; cls: string } {
  if (!model.ready) return { key: 'mod.notReady', cls: 'err' };
  if (!model.launchable) return { key: 'mod.noProfile', cls: 'warn' };
  return { key: 'mod.ready', cls: 'on' };
}

const ACTIVE_STATES: DownloadState[] = ['queued', 'downloading', 'verifying', 'installing'];

interface DownloadTarget {
  id: string;
  display_name: string;
}

interface MergedRow {
  key: string;
  strata?: StrataCatalogItem;
  gguf?: CatalogItem;
  local?: LocalModel;
}

function normPath(p: string): string {
  return p.replace(/\\/g, '/').replace(/\/+/g, '/').toLowerCase();
}

/** Mirrors strata_catalog::StrataModel::matches_config_name on the backend. */
function strataMatches(item: StrataCatalogItem, localName: string): boolean {
  const name = localName.trim().toLowerCase();
  const model = item.model.toLowerCase();
  switch (item.family) {
    case 'qwen4-35b-a3b':
      return name.includes('qwen4-35b-a3b') && name.endsWith(`-${model}`);
    case 'qwen36':
      return name.endsWith(`qwen3.6-35b-a3b-${model}`) || name.includes(`qwen36-${model}`);
    case 'qwen':
      return name.endsWith(`qwen3.8-flash-next-${model}`);
    case 'deepseek41':
      return name.endsWith(`deepseek-v4.1-flash-${model}`) || name.endsWith(`deepseek-v4.1-flash-1214-${model}`);
    default:
      return false;
  }
}

function ggufMatches(item: CatalogItem, m: LocalModel): boolean {
  if (m.format !== 'gguf') return false;
  const lp = normPath(m.path);
  const dp = normPath(item.dest_path);
  if (dp && lp === dp) return true;
  const file = item.file_name.toLowerCase();
  if (lp !== file && !lp.endsWith(`/${file}`)) return false;
  if (!dp) return false;
  const dpParts = dp.split('/');
  const lpParts = lp.split('/');
  return dpParts.length >= 2 && lpParts.length >= 2 && dpParts[dpParts.length - 2] === lpParts[lpParts.length - 2];
}

function downloadStatus(state: DownloadState): { key: I18nKey; cls: string } {
  switch (state) {
    case 'queued':
      return { key: 'mod.queued', cls: 'warn' };
    case 'downloading':
      return { key: 'mod.downloading', cls: 'warn' };
    case 'paused':
      return { key: 'mod.paused', cls: 'warn' };
    case 'verifying':
      return { key: 'mod.verifying', cls: 'warn' };
    case 'installing':
      return { key: 'mod.dlInstalling', cls: 'warn' };
    case 'ready':
      return { key: 'mod.installed', cls: 'on' };
    case 'failed':
      return { key: 'mod.failed', cls: 'err' };
    case 'cancelled':
      return { key: 'mod.cancelled', cls: 'warn' };
    default:
      return { key: 'mod.download', cls: 'off' };
  }
}

export default function Models({ snapshot, lang, domain, demo, onCopy, onToast, onSnapshot, onGo }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [name, setName] = useState(snapshot.model_name);
  const [path, setPath] = useState(snapshot.model_path ?? '');
  const [saving, setSaving] = useState(false);
  const [scan, setScan] = useState<ModelScan | null>(null);
  const [scanning, setScanning] = useState(false);
  const [selectingId, setSelectingId] = useState<string | null>(null);
  const [catalog, setCatalog] = useState<CatalogView | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const [modelTab, setModelTab] = useState<'llm' | 'media'>(() => {
    try {
      const v = localStorage.getItem('finestar.modelsTab');
      if (v === 'media' || v === 'llm') return v;
    } catch {}
    return domain === 'view' ? 'media' : 'llm';
  });
  useEffect(() => {
    setModelTab(domain === 'view' ? 'media' : 'llm');
  }, [domain]);
  const activeRef = useRef(false);
  const [mediaCatalog, setMediaCatalog] = useState<MediaCatalog | null>(null);
  const [mediaSnap, setMediaSnap] = useState<MediaSnapshot | null>(null);
  const [mediaBusyId, setMediaBusyId] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const [confirm, setConfirm] = useState<{ kind: 'cancel' | 'switch'; target: DownloadTarget | LocalModel } | null>(null);

  useEffect(() => {
    setName(snapshot.model_name);
    setPath(snapshot.model_path ?? '');
  }, [snapshot.model_name, snapshot.model_path]);

  const loadModels = useCallback(async () => {
    if (demo) return;
    setScanning(true);
    const data = await fetchModels();
    setScanning(false);
    if (data) setScan(data);
    else onToast(t('mod.scanFailed'));
  }, [demo, lang]);

  const loadCatalog = useCallback(async () => {
    if (demo) return;
    const data = await fetchCatalog();
    if (!data) return;
    setCatalog(data);
    const active = data.models.some((m) => m.job && ACTIVE_STATES.includes(m.job.state))
      || (data.strata_models ?? []).some((m) => m.job && ACTIVE_STATES.includes(m.job.state));
    if (activeRef.current && !active) loadModels();
    activeRef.current = active;
  }, [demo, loadModels]);

  const loadMedia = useCallback(async () => {
    if (demo) return;
    const [c, s] = await Promise.all([fetchMediaCatalog(), fetchMediaSnapshot()]);
    if (c) setMediaCatalog(c);
    if (s) setMediaSnap(s);
  }, [demo]);

  const startMediaBundle = async (bundleId: string) => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setMediaBusyId(bundleId);
    const res = await downloadMediaBundle(bundleId);
    setMediaBusyId(null);
    if (res.ok) {
      onToast(t('mod.queuedToast'));
      loadMedia();
    } else {
      onToast(`${t('mod.startDownloadFail')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const startMediaModel = async (modelId: string) => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setMediaBusyId(modelId);
    const res = await downloadMediaModels([modelId]);
    setMediaBusyId(null);
    if (res.ok) {
      onToast(t('mod.queuedToast'));
      loadMedia();
    } else {
      onToast(`${t('mod.startDownloadFail')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const hasActiveJob = !!catalog && (
    catalog.models.some((m) => m.job && ACTIVE_STATES.includes(m.job.state))
    || (catalog.strata_models ?? []).some((m) => m.job && ACTIVE_STATES.includes(m.job.state))
  );

  useEffect(() => {
    if (demo) return;
    loadModels();
    loadCatalog();
    loadMedia();
  }, [demo, loadModels, loadCatalog, loadMedia]);

  useEffect(() => {
    if (demo) return;
    const timer = window.setInterval(loadMedia, 4000);
    return () => window.clearInterval(timer);
  }, [demo, loadMedia]);

  useEffect(() => {
    if (demo || !hasActiveJob) return;
    const timer = window.setInterval(() => {
      loadCatalog();
    }, 1000);
    return () => window.clearInterval(timer);
  }, [demo, hasActiveJob, loadCatalog]);

  const startDl = async (m: DownloadTarget) => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setBusyId(m.id);
    const res = await startDownload(m.id);
    setBusyId(null);
    if (res.ok) {
      onToast(t('mod.downloadStarted', { name: m.display_name }));
      loadCatalog();
    } else {
      onToast(`${t('mod.downloadFailed')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const pauseDl = async (m: DownloadTarget) => {
    if (demo) return;
    setBusyId(m.id);
    const res = await pauseDownload(m.id);
    setBusyId(null);
    if (!res.ok) onToast(`${t('mod.pauseFailed')}${res.error ? `：${res.error}` : ''}`);
    loadCatalog();
  };

  const cancelDlNow = async (m: DownloadTarget) => {
    if (demo) return;
    setBusyId(m.id);
    const res = await cancelDownload(m.id);
    setBusyId(null);
    if (!res.ok) onToast(`${t('mod.cancelFailed')}${res.error ? `：${res.error}` : ''}`);
    loadCatalog();
  };

  const cancelDl = (m: DownloadTarget) => {
    setConfirm({ kind: 'cancel', target: m });
  };

  const useModelNow = async (model: LocalModel) => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setSelectingId(model.id);
    const res = await selectModel(model.id);
    setSelectingId(null);
    if (res.ok) {
      if (res.data) onSnapshot(res.data);
      onToast(t('mod.selectedToast', { name: model.name }));
      loadModels();
    } else {
      onToast(`${t('mod.selectFailed')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const useModel = (model: LocalModel) => {
    if (demo || snapshot.state === 'available' || (snapshot.live?.active_streams ?? 0) > 0) {
      setConfirm({ kind: 'switch', target: model });
    } else {
      useModelNow(model);
    }
  };

  const save = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      onGo('overview');
      return;
    }
    setSaving(true);
    const cfg = await fetchConfig();
    if (!cfg) {
      setSaving(false);
      onToast(t('toast.saveFailed', { error: 'config' }));
      return;
    }
    const nextPath = path.trim();
    const pathChanged = nextPath !== cfg.model_path.trim();
    const res = await saveConfig({
      ...cfg,
      model_name: name.trim(),
      model_path: nextPath,
      model_id: pathChanged ? '' : cfg.model_id,
      model_profile: pathChanged ? '' : cfg.model_profile,
    });
    setSaving(false);
    if (res.ok) {
      if (res.data) onSnapshot(res.data);
      onToast(t('mod.saved'));
      loadModels();
      onGo('overview');
    } else {
      onToast(t('toast.saveFailed', { error: res.error ?? 'unknown' }));
    }
  };

  const localModels = scan?.models ?? [];
  const snapPath = snapshot.model_path ?? '';
  const currentLocal =
    (scan?.selected_id ? localModels.find((m) => m.id === scan.selected_id) : undefined) ??
    (snapPath ? localModels.find((m) => normPath(m.path) === normPath(snapPath)) : undefined) ??
    (snapshot.model_name ? localModels.find((m) => m.name === snapshot.model_name) : undefined);

  const rowIsCurrent = (row: MergedRow): boolean => {
    if (row.local && currentLocal) return row.local.id === currentLocal.id;
    if (row.gguf && snapPath && normPath(row.gguf.dest_path) === normPath(snapPath)) return true;
    if (row.strata && row.strata.installed && snapshot.model_name) {
      return strataMatches(row.strata, snapshot.model_name) || row.strata.display_name === snapshot.model_name;
    }
    return false;
  };

  const usedLocal = new Set<string>();
  const rows: MergedRow[] = [];
  for (const item of catalog?.strata_models ?? []) {
    const local = localModels.find((m) => m.format === 'strata' && !usedLocal.has(m.id) && strataMatches(item, m.name));
    if (local) usedLocal.add(local.id);
    rows.push({ key: `strata:${item.id}`, strata: item, local });
  }
  for (const item of catalog?.models ?? []) {
    const local = localModels.find((m) => !usedLocal.has(m.id) && ggufMatches(item, m));
    if (local) usedLocal.add(local.id);
    rows.push({ key: `gguf:${item.id}`, gguf: item, local });
  }
  for (const m of localModels) {
    if (usedLocal.has(m.id)) continue;
    rows.push({ key: `local:${m.id}`, local: m });
  }
  const rowRank = (row: MergedRow): number => {
    if (rowIsCurrent(row)) return 0;
    if (row.local || row.strata?.installed || row.gguf?.installed) return 1;
    return 2;
  };
  rows.sort((a, b) => rowRank(a) - rowRank(b));

  const modelsDir = scan?.models_dir ?? catalog?.models_dir ?? null;
  const q = query.trim().toLowerCase();
  const shownRows = q
    ? rows.filter((r) => {
        const label = (r.local?.name ?? r.strata?.display_name ?? r.gguf?.display_name ?? '').toLowerCase();
        const id = (r.local?.id ?? r.strata?.id ?? r.gguf?.id ?? '').toLowerCase();
        const desc = ((r.strata?.description ?? r.gguf?.description ?? '') as string).toLowerCase();
        return label.includes(q) || id.includes(q) || desc.includes(q);
      })
    : rows;
  const bundles = (mediaCatalog?.bundles ?? mediaSnap?.catalog_ready ?? []).filter(
    (b: MediaBundleStatus) => !q || `${b.display_name} ${b.description} ${b.id}`.toLowerCase().includes(q),
  );
  const mediaModels = (mediaCatalog?.models ?? []).filter(
    (m: MediaModelView) => !q || `${m.display_name} ${m.subdir}/${m.filename}`.toLowerCase().includes(q),
  );

  return (
    <section className="screen" id="screen-models">
      <div className="pagehead">
        <h1>{t('mod.title')}</h1>
        <span className="tag">MODELS · 01</span>
        <span className="sub">{t('mod.sub')}</span>
      </div>
      <div className="pagescroll">
      <div className="tabs" role="tablist">
        <button type="button" role="tab" aria-selected={modelTab === 'llm'} className={modelTab === 'llm' ? 'on' : ''} onClick={() => setModelTab('llm')}>{t('mod.tabLang')}</button>
        <button type="button" role="tab" aria-selected={modelTab === 'media'} className={modelTab === 'media' ? 'on' : ''} onClick={() => setModelTab('media')}>{t('mod.tabMedia')}</button>
      </div>
      <div className="banner" style={{ marginBottom: 10 }}>
        <span>{t('mod.guide')}</span>
      </div>
      <div className="grid">
        {modelTab === 'llm' && (
        <>
        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('mod.current')}</h2>
            <span className="en">CURRENT</span>
            <div className="r">{snapshot.state === 'available' ? <span className="pill good">{t('state.running')}</span> : <span className="pill off">{t('state.stopped')}</span>}</div>
          </div>
          <div className="formgrid">
            <div className="field">
              <label>{t('mod.name')}</label>
              <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder="qwen3.8-flash-next" />
            </div>
            <div className="field">
              <label>{t('set.upstream')}</label>
              <div style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0 }}>
                <input type="text" value={snapshot.local_base_url} readOnly style={{ flex: 1, minWidth: 0 }} />
                <CopyButton lang={lang} onClick={() => onCopy(snapshot.local_base_url)} />
              </div>
            </div>
            <div className="field wide">
              <label>{t('mod.path')}</label>
              <input type="text" value={path} onChange={(e) => setPath(e.target.value)} placeholder="/models/qwen3.8-flash-next.gguf" />
              <span className="hint">{t('mod.setHint')}</span>
            </div>
          </div>
          <div className="formactions">
            <button className="btn amber" disabled={saving} onClick={save}>
              {saving ? t('c.saving') : t('mod.save')}
            </button>
            <span className="rowflex" style={{ alignItems: 'center', gap: 6, fontSize: 'var(--fs-sm)', color: snapshot.model_path ? 'var(--ok)' : 'var(--warn)' }}>
              <i style={{ width: 7, height: 7, borderRadius: '50%', background: 'currentColor', flex: 'none' }} />
              {snapshot.model_path
                ? `${t('mod.currentReady')}${snapshot.model_name ? ` · ${snapshot.model_name}` : ''}`
                : t('mod.currentNotReady')}
            </span>
          </div>
        </div>

        <div className="panel modelpanel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('mod.libraryTitle')}</h2>
            <span className="en">LIBRARY</span>
            <div className="r">
              <button
                className="btn ghost sm"
                onClick={() => {
                  try { localStorage.setItem('finestar.settingsTab', 'proxy'); } catch {}
                  onGo('settings');
                }}
              >
                {t('mod.proxyBtn')}
              </button>
              <button
                className="btn ghost sm"
                disabled={scanning || demo}
                onClick={() => {
                  loadModels();
                  loadCatalog();
                }}
              >
                {scanning ? t('mod.rescanning') : t('mod.rescan')}
              </button>
            </div>
          </div>
          <div className="pb" style={{ paddingTop: 8, paddingBottom: 8 }}>
            <div className="small muted">{t('mod.libraryNote')}</div>
            <div className="search" style={{ marginTop: 6, marginBottom: 2 }}>
              <span>⌕</span>
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t('mod.search')}
                aria-label={t('mod.search')}
              />
            </div>
            {!demo && (scan || catalog) && (
              <div className="rowflex" style={{ marginTop: 4, flexWrap: 'wrap', gap: 8 }}>
                <span className="small" style={{ color: 'var(--ink-3)', fontFamily: 'var(--mono)', wordBreak: 'break-all' }}>
                  {t('mod.dir')}: {modelsDir ?? '—'}
                  {scan?.locmodel_dir ? ` · ${t('mod.locmodelDir')}: ${scan.locmodel_dir}` : ''}
                </span>
                {!modelsDir && (
                  <button className="btn amber sm" onClick={() => onGo('settings')}>
                    {t('set.title')}
                  </button>
                )}
              </div>
            )}
          </div>
          {demo ? (
            <div className="pb">
              <div className="note" style={{ marginTop: 0, paddingTop: 0, borderTop: 0 }}>{t('mod.catalogNote')}</div>
            </div>
          ) : rows.length === 0 ? (
            <div className="pb">
              <div className="note" style={{ marginTop: 0, paddingTop: 0, borderTop: 0 }}>
                {!scan && !catalog ? t('mod.rescanning') : scanning ? t('mod.rescanning') : t('mod.empty')}
              </div>
            </div>
          ) : (
            <div className="tablewrap">
              <table className="table">
                <thead>
                  <tr>
                    <th style={{ width: '38%' }}>{t('mod.colModel')}</th>
                    <th>{t('mod.colSpec')}</th>
                    <th>{t('mod.colQuant')}</th>
                    <th>{t('mod.colSize')}</th>
                    <th>{t('mod.colCaps')} / {t('mod.colHardware')}</th>
                    <th>{t('mod.colStatus')}</th>
                    <th>{t('mod.colAction')}</th>
                  </tr>
                </thead>
                <tbody>
                  {shownRows.length === 0 && (
                    <tr>
                      <td colSpan={7} className="emptycell">
                        {t('mod.noMatch')}
                      </td>
                    </tr>
                  )}
                  {shownRows.map((row) => {
                    const strata = row.strata;
                    const gguf = row.gguf;
                    const local = row.local;
                    const catalogModel = strata ?? gguf;
                    const target: DownloadTarget | null = catalogModel
                      ? { id: catalogModel.id, display_name: catalogModel.display_name }
                      : null;
                    const isCurrent = rowIsCurrent(row);
                    const name = local?.name ?? catalogModel?.display_name ?? '—';
                    const spec = gguf ? gguf.params : strata ? 'strata' : local?.format ?? '—';
                    const quant = strata?.quant ?? gguf?.quant ?? local?.quant ?? '—';
                    const sizeBytes = strata?.size_bytes ?? gguf?.size_bytes ?? local?.size_bytes ?? 0;
                    const job = strata?.job ?? gguf?.job ?? null;
                    const active = !!job && ACTIVE_STATES.includes(job.state);
                    const paused = job?.state === 'paused';
                    const failed = job?.state === 'failed';
                    const installedCatalog = !!(strata?.installed || gguf?.installed) || job?.state === 'ready';
                    const busy = target ? busyId === target.id : false;
                    const localBusy = local ? selectingId === local.id : false;
                    const pct = job && job.total_bytes > 0 ? Math.max(0, Math.min(100, (job.downloaded_bytes / job.total_bytes) * 100)) : 0;
                    const status = job ? downloadStatus(job.state) : null;
                    const blocked = hasActiveJob && !active && !paused;
                    const localStatus = local ? statusOf(local) : null;
                    const progress = job && (active || paused || failed) ? (
                      <div style={{ marginTop: 4 }}>
                        {(active || paused) && job.total_bytes > 0 && (
                          <div className="small muted mono">
                            {Math.round(pct)}%
                          </div>
                        )}
                        {failed && job.error && (
                          <div className="small" style={{ color: '#E08A78', marginTop: 3, wordBreak: 'break-word', maxWidth: 220 }}>
                            {job.error}
                          </div>
                        )}
                      </div>
                    ) : null;
                    return (
                      <tr key={row.key} className={isCurrent ? 'current' : undefined}>
                        <td style={{ width: '38%' }}>
                          <b>{name}</b>
                          {isCurrent && <span className="pill on" style={{ marginLeft: 6 }}>{t('mod.selected')}</span>}
                          {strata && <span className="pill strata" style={{ marginLeft: 6 }}>{t('mod.strataBadge')}</span>}
                          <span className="pill off" style={{ marginLeft: 6 }}>{t('mod.tabLang')}</span>
                          {(strata?.recommended || gguf?.recommended) && (
                            <span className="pill on" style={{ marginLeft: 6 }}>{t('mod.recommended')}</span>
                          )}
                          {catalogModel?.description && (
                            <div className="small muted" style={{ marginTop: 2 }}>{catalogModel.description}</div>
                          )}
                          <div
                            className="small muted"
                            style={{ fontFamily: 'var(--mono)', wordBreak: 'break-all', marginTop: 2 }}
                            title={local ? (local.profile ? `${local.path}\n${local.profile}` : local.path) : undefined}
                          >
                            {local
                              ? `${local.engine ? `${local.engine} · ` : ''}${local.source} · ${local.path}`
                              : strata
                                ? `strata · ${strata.family} / ${strata.model}`
                                : gguf
                                  ? `${gguf.repo}/${gguf.file_name}`
                                  : ''}
                          </div>
                        </td>
                        <td className="n">{spec}</td>
                        <td className="n">{quant}</td>
                        <td className="n">
                          {strata ? `≈ ${fmtBytes(sizeBytes)}` : fmtBytes(sizeBytes)}
                          {gguf && (
                            <div className="small muted" style={{ fontFamily: 'inherit' }}>
                              ≥ {gguf.min_ram_gb} GB / {t('mod.colRam')} {gguf.recommended_ram_gb} GB
                            </div>
                          )}
                        </td>
                        <td>
                          {strata ? (
                            <div className="small" style={{ whiteSpace: 'nowrap' }}>
                              {strata.min_vram_gb > 0 ? `≥ ${strata.min_vram_gb} GB ${t('mod.vram')}` : ''}
                              {strata.min_ram_gb > 0 && (
                                <div className="small muted" style={{ fontFamily: 'inherit' }}>≥ {strata.min_ram_gb} GB {t('mod.ram')}</div>
                              )}
                              {strata.min_vram_gb === 0 && strata.min_ram_gb === 0 && '—'}
                            </div>
                          ) : gguf ? (
                            <div className="rowflex" style={{ flexWrap: 'wrap', gap: 4 }}>
                              {gguf.capabilities.map((c) => (
                                <span key={c} className="pill off">{c}</span>
                              ))}
                            </div>
                          ) : (
                            <span className="small muted" style={{ fontFamily: 'var(--mono)' }}>{local?.source ?? '—'}</span>
                          )}
                        </td>
                        <td style={{ minWidth: 150 }}>
                          {localStatus ? (
                            <>
                              <span className={`pill ${localStatus.cls}`}>{t(localStatus.key)}</span>
                              {progress}
                            </>
                          ) : installedCatalog && !active && !paused && !failed ? (
                            <span className="pill on">{t('mod.installed')}</span>
                          ) : status ? (
                            <>
                              <span className={`pill ${status.cls}`}>{t(status.key)}</span>
                              {progress}
                            </>
                          ) : (
                            <span className="pill off">—</span>
                          )}
                        </td>
                        <td>
                          <div className="rowflex" style={{ flexWrap: 'wrap', gap: 4 }}>
                            {local ? (
                              <button
                                className={`btn sm ${isCurrent ? 'ghost' : 'amber'}`}
                                disabled={localBusy || isCurrent || !local.ready || !local.launchable}
                                onClick={() => useModel(local)}
                              >
                                {localBusy ? t('mod.using') : isCurrent ? t('mod.selected') : t('mod.use')}
                              </button>
                            ) : target ? (
                              <>
                                {active && (
                                  <>
                                    <button className="btn ghost sm" disabled={busy} onClick={() => pauseDl(target)}>
                                      {t('mod.pause')}
                                    </button>
                                    <button className="btn ghost sm" disabled={busy} onClick={() => cancelDl(target)}>
                                      {t('mod.cancel')}
                                    </button>
                                  </>
                                )}
                                {paused && (
                                  <>
                                    <button className="btn amber sm" disabled={busy || hasActiveJob} onClick={() => startDl(target)}>
                                      {t('mod.resume')}
                                    </button>
                                    <button className="btn ghost sm" disabled={busy} onClick={() => cancelDl(target)}>
                                      {t('mod.cancel')}
                                    </button>
                                  </>
                                )}
                                {failed && (
                                  <>
                                    <button className="btn amber sm" disabled={busy || blocked} onClick={() => startDl(target)}>
                                      {t('mod.resume')}
                                    </button>
                                    <button className="btn ghost sm" disabled={busy} onClick={() => cancelDl(target)}>
                                      {t('mod.cancel')}
                                    </button>
                                  </>
                                )}
                                {!installedCatalog && !active && !paused && !failed && (
                                  <button className="btn amber sm" disabled={busy || blocked} onClick={() => startDl(target)}>
                                    {busy ? t('mod.downloading') : t('mod.download')}
                                  </button>
                                )}
                                {installedCatalog && !active && !paused && !failed && (
                                  <span className="small muted">—</span>
                                )}
                              </>
                            ) : null}
                          </div>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </div>
        </>
        )}

        {modelTab === 'media' && (
        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('mod.mediaTitle')}</h2>
            <span className="en">MEDIA MODELS</span>
            <div className="r">
              <span className="small muted">
                {mediaSnap ? t('mod.mediaReady', { done: mediaSnap.readiness.installed_models, total: mediaSnap.readiness.total_models }) : t('mod.loading')}
              </span>
            </div>
          </div>
          <div className="pb">
            <div className="small muted" style={{ marginBottom: 8 }}>
              {t('mod.mediaDesc')}
            </div>
            <div className="search" style={{ marginBottom: 10 }}>
              <span>⌕</span>
              <input
                type="search"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder={t('mod.search')}
                aria-label={t('mod.search')}
              />
            </div>
            {mediaSnap?.model_download?.active && (
              <div className="mdl-progress">
                <div className="mdl-progress-top">
                  <span>{mediaSnap.model_download.display_name ?? t('mod.preparing')}</span>
                  <span className="muted">·</span>
                  <span>{Math.round(((mediaSnap.model_download.downloaded_bytes ?? 0) / Math.max(1, mediaSnap.model_download.total_bytes ?? 1)) * 100)}%</span>
                  {mediaSnap.model_download.queued ? <span className="muted">{t('mod.queueMore', { n: mediaSnap.model_download.queued })}</span> : null}
                </div>
                <div className="mdl-bar">
                  <i
                    style={{
                      width: `${Math.round(((mediaSnap.model_download.downloaded_bytes ?? 0) / Math.max(1, mediaSnap.model_download.total_bytes ?? 1)) * 100)}%`,
                    }}
                  />
                </div>
              </div>
            )}
            {mediaSnap?.model_download?.error && (
              <div className="small errc" style={{ marginBottom: 8, wordBreak: 'break-all' }}>{mediaSnap.model_download.error}</div>
            )}
            <div className="bundle-grid">
              {bundles.map((b: MediaBundleStatus) => (
                <div key={b.id} className={`bundle-card${b.ready ? ' ready' : ''}`}>
                  <div className="bundle-hd">
                    <b className="bundle-name">{b.display_name}</b>
                    <span className="pill view">{t('mod.tabMedia')}</span>
                    {b.recommended && (
                      <span className="pill on">{t('mod.recommended')}</span>
                    )}
                    <span className={b.ready ? 'small ok' : 'small warnc'}>
                      {b.ready ? `✓ ${t('mod.installed')}` : t('mod.files', { done: b.installed_count, total: b.total_count })}
                    </span>
                  </div>
                  <div className="bundle-desc">{b.description}</div>
                  <div className="bundle-meta">
                    {t('mod.total')} {fmtBytes(b.total_bytes)} · {t('mod.minVram')} {b.min_vram_gb} GB
                    {!b.ready && ` · ${t('mod.missing')} ${fmtBytes(b.missing_bytes)}`}
                  </div>
                  <div className="bundle-acts">
                    {!b.ready && (
                      <button
                        className="btn amber"
                        disabled={!!mediaBusyId || !!mediaSnap?.model_download?.active}
                        onClick={() => startMediaBundle(b.id)}
                      >
                        {b.installed_count > 0 ? t('mod.downloadMissing') : t('mod.downloadBundle')}
                      </button>
                    )}
                    {b.ready && <span className="bundle-ok">{t('mod.usable')}</span>}
                  </div>
                </div>
              ))}
            </div>
            {mediaModels.length > 0 && (
              <div className="mediafile-list">
                <b className="mediafile-title">{t('mod.fileList')}</b>
                <div className="mediafile-rows">
                  {mediaModels.map((m: MediaModelView) => (
                    <div key={m.id} className="mediafile-row">
                      <span className={`mediafile-mark${m.installed ? ' on' : ''}`}>{m.installed ? '✓' : '·'}</span>
                      <span className="mediafile-name">{m.display_name}</span>
                      <span className="pill view">{t('mod.tabMedia')}</span>
                      <span className="mediafile-path">{m.subdir}/{m.filename}</span>
                      <span className="mediafile-size">{fmtBytes(m.size_bytes)}</span>
                      {!m.installed && (
                        <button
                          className="btn amber sm"
                          disabled={!!mediaBusyId || !!mediaSnap?.model_download?.active}
                          onClick={() => startMediaModel(m.id)}
                        >
                          {t('mod.downloadOne')}
                        </button>
                      )}
                    </div>
                  ))}
                </div>
              </div>
            )}
          </div>
        </div>
        )}
      </div>
      </div>
      {confirm && (
        <ConfirmDialog
          lang={lang}
          title={confirm.kind === 'cancel'
            ? t('dlg.cancelDownload.title', { name: (confirm.target as DownloadTarget).display_name })
            : t('dlg.switchModel.title', { model: (confirm.target as LocalModel).name })}
          body={confirm.kind === 'cancel'
            ? t('dlg.cancelDownload.body')
            : t('dlg.switchModel.body', { n: snapshot.live?.active_streams ?? 0 })}
          onClose={() => setConfirm(null)}
          actions={confirm.kind === 'cancel'
            ? [
                { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setConfirm(null) },
                { label: t('dlg.cancelDownload.keep'), kind: 'err', onClick: () => { const m = confirm.target as DownloadTarget; setConfirm(null); cancelDlNow(m); } },
              ]
            : [
                { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setConfirm(null) },
                { label: t('dlg.switchModel.confirm'), kind: 'amber', onClick: () => { const m = confirm.target as LocalModel; setConfirm(null); useModelNow(m); } },
              ]}
        />
      )}
    </section>
  );
}
