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
import type { Lang, Page, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  demo: boolean;
  onToast: (msg: string) => void;
  onSnapshot: (s: ServiceSnapshot) => void;
  onGo: (page: Page) => void;
}

function fmtBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '—';
  const gb = bytes / 1_073_741_824;
  if (gb >= 1) return `${gb.toFixed(2)} GB`;
  const mb = bytes / 1_048_576;
  return `${mb.toFixed(mb >= 100 ? 0 : 1)} MB`;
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

type DownloadRow =
  | { kind: 'strata'; m: StrataCatalogItem }
  | { kind: 'gguf'; m: CatalogItem };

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

function fmtSpeed(bps: number): string {
  if (!bps || bps <= 0) return '';
  const mb = bps / 1_048_576;
  if (mb >= 1) return `${mb.toFixed(1)} MB/s`;
  return `${(bps / 1024).toFixed(0)} KB/s`;
}

function fmtEta(secs: number | null): string {
  if (!secs || secs <= 0) return '';
  const h = Math.floor(secs / 3600);
  const m = Math.floor((secs % 3600) / 60);
  const s = Math.floor(secs % 60);
  if (h > 0) return `${h}h ${m}m`;
  if (m > 0) return `${m}m ${s}s`;
  return `${s}s`;
}

export default function Models({ snapshot, lang, demo, onToast, onSnapshot, onGo }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [name, setName] = useState(snapshot.model_name);
  const [path, setPath] = useState(snapshot.model_path ?? '');
  const [saving, setSaving] = useState(false);
  const [scan, setScan] = useState<ModelScan | null>(null);
  const [scanning, setScanning] = useState(false);
  const [selectingId, setSelectingId] = useState<string | null>(null);
  const [catalog, setCatalog] = useState<CatalogView | null>(null);
  const [busyId, setBusyId] = useState<string | null>(null);
  const activeRef = useRef(false);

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

  const hasActiveJob = !!catalog && (
    catalog.models.some((m) => m.job && ACTIVE_STATES.includes(m.job.state))
    || (catalog.strata_models ?? []).some((m) => m.job && ACTIVE_STATES.includes(m.job.state))
  );

  useEffect(() => {
    if (demo) return;
    loadModels();
    loadCatalog();
  }, [demo, loadModels, loadCatalog]);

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

  const cancelDl = async (m: DownloadTarget) => {
    if (demo) return;
    setBusyId(m.id);
    const res = await cancelDownload(m.id);
    setBusyId(null);
    if (!res.ok) onToast(`${t('mod.cancelFailed')}${res.error ? `：${res.error}` : ''}`);
    loadCatalog();
  };

  const useModel = async (model: LocalModel) => {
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

  const models = scan?.models ?? [];
  const downloadRows: DownloadRow[] = [
    ...(catalog?.strata_models ?? []).map((m) => ({ kind: 'strata' as const, m })),
    ...(catalog?.models ?? []).map((m) => ({ kind: 'gguf' as const, m })),
  ];

  return (
    <section className="screen" id="screen-models">
      <div className="pagehead">
        <h1>{t('mod.title')}</h1>
        <span className="tag">MODELS · 01</span>
        <span className="sub">{t('mod.sub')}</span>
      </div>
      <div className="pagescroll">
      <div className="grid">
        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('mod.current')}</h2>
            <span className="en">CURRENT</span>
            <div className="r">{snapshot.state === 'available' ? <span className="pill on">{t('state.running')}</span> : <span className="pill off">{t('state.stopped')}</span>}</div>
          </div>
          <div className="formgrid">
            <div className="field">
              <label>{t('mod.name')}</label>
              <input type="text" value={name} onChange={(e) => setName(e.target.value)} placeholder="qwen3.8-flash-next" />
            </div>
            <div className="field">
              <label>{t('set.upstream')}</label>
              <input type="text" value={snapshot.local_base_url} readOnly />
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
            <span className="small muted">{snapshot.model_name || t('mod.none')}</span>
          </div>
        </div>

        <div className="panel libpanel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('mod.catalogTitle')}</h2>
            <span className="en">LIBRARY</span>
            <div className="r">
              <button className="btn ghost" disabled={scanning || demo} onClick={loadModels} style={{ fontSize: 11, padding: '4px 9px' }}>
                {scanning ? t('mod.rescanning') : t('mod.rescan')}
              </button>
            </div>
          </div>
          <div className="pb" style={{ paddingTop: 8, paddingBottom: 8 }}>
            <div className="small muted">{t('mod.libraryNote')}</div>
            {!demo && scan && (
              <div className="small" style={{ marginTop: 4, color: 'var(--ink-3)', fontFamily: 'var(--mono)', wordBreak: 'break-all' }}>
                {t('mod.dir')}: {scan.models_dir ?? '—'}
                {scan.locmodel_dir ? ` · ${t('mod.locmodelDir')}: ${scan.locmodel_dir}` : ''}
              </div>
            )}
          </div>
          {demo ? (
            <div className="pb">
              <div className="note" style={{ marginTop: 0, paddingTop: 0, borderTop: 0 }}>{t('mod.catalogNote')}</div>
            </div>
          ) : models.length === 0 ? (
            <div className="pb">
              <div className="note" style={{ marginTop: 0, paddingTop: 0, borderTop: 0 }}>
                {scanning ? t('mod.rescanning') : t('mod.empty')}
              </div>
            </div>
          ) : (
            <div className="tablewrap">
              <table className="table">
                <thead>
                  <tr>
                    <th>{t('mod.colModel')}</th>
                    <th>{t('mod.colFormat')}</th>
                    <th>{t('mod.colQuant')}</th>
                    <th>{t('mod.colSize')}</th>
                    <th>{t('mod.colStatus')}</th>
                    <th>{t('mod.colAction')}</th>
                  </tr>
                </thead>
                <tbody>
                  {models.map((m) => {
                    const isCurrent = scan?.selected_id === m.id;
                    const status = statusOf(m);
                    const busy = selectingId === m.id;
                    return (
                      <tr key={m.id} style={isCurrent ? { background: '#1D2321' } : undefined}>
                        <td>
                          <b>{m.name}</b>
                          {isCurrent && <span className="pill on" style={{ marginLeft: 6 }}>{t('mod.selected')}</span>}
                          <div className="small muted" style={{ fontFamily: 'var(--mono)', wordBreak: 'break-all', marginTop: 2 }} title={m.profile ? `${m.path}\n${m.profile}` : m.path}>
                            {m.source} · {m.path}
                          </div>
                        </td>
                        <td className="n">{m.format}</td>
                        <td className="n">{m.quant ?? '—'}</td>
                        <td className="n">{fmtBytes(m.size_bytes)}</td>
                        <td>
                          <span className={`pill ${status.cls}`}>{t(status.key)}</span>
                        </td>
                        <td>
                          <button
                            className={`btn ${isCurrent ? 'ghost' : 'amber'}`}
                            disabled={busy || isCurrent || !m.ready || !m.launchable}
                            onClick={() => useModel(m)}
                            style={{ fontSize: 11, padding: '4px 9px' }}
                          >
                            {busy ? t('mod.using') : t('mod.use')}
                          </button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </div>

        <div className="panel dlpanel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('mod.downloadTitle')}</h2>
            <span className="en">DOWNLOAD</span>
            <div className="r">
              <button className="btn ghost" disabled={scanning || demo} onClick={() => loadCatalog()} style={{ fontSize: 11, padding: '4px 9px' }}>
                {t('mod.rescan')}
              </button>
            </div>
          </div>
          <div className="pb" style={{ paddingTop: 8, paddingBottom: 8 }}>
            <div className="small muted">{t('mod.downloadNote')}</div>
            {!demo && catalog && (
              <div className="small" style={{ marginTop: 4, color: 'var(--ink-3)', fontFamily: 'var(--mono)', wordBreak: 'break-all' }}>
                {t('mod.dir')}: {catalog.models_dir ?? '—'}
                {!catalog.models_dir && (
                  <button className="btn amber" onClick={() => onGo('settings')} style={{ fontSize: 11, padding: '3px 8px', marginLeft: 8 }}>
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
          ) : !catalog ? (
            <div className="pb">
              <div className="note" style={{ marginTop: 0, paddingTop: 0, borderTop: 0 }}>{t('mod.rescanning')}</div>
            </div>
          ) : (
            <div className="tablewrap dlscroll">
              <table className="table">
                <thead>
                  <tr>
                    <th>{t('mod.colModel')}</th>
                    <th>{t('mod.colParams')}</th>
                    <th>{t('mod.colQuant')}</th>
                    <th>{t('mod.colSize')}</th>
                    <th>{t('mod.colCaps')} / {t('mod.colHardware')}</th>
                    <th>{t('mod.colLicense')}</th>
                    <th>{t('mod.colStatus')}</th>
                    <th>{t('mod.colAction')}</th>
                  </tr>
                </thead>
                <tbody>
                  {downloadRows.map((row) => {
                    const m = row.m;
                    const isStrata = row.kind === 'strata';
                    const strata = row.kind === 'strata' ? row.m : null;
                    const gguf = row.kind === 'gguf' ? row.m : null;
                    const job = m.job;
                    const active = !!job && ACTIVE_STATES.includes(job.state);
                    const paused = job?.state === 'paused';
                    const failed = job?.state === 'failed';
                    const installed = m.installed || job?.state === 'ready';
                    const busy = busyId === m.id;
                    const pct = job && job.total_bytes > 0 ? Math.max(0, Math.min(100, (job.downloaded_bytes / job.total_bytes) * 100)) : 0;
                    const status = job ? downloadStatus(job.state) : null;
                    const blocked = hasActiveJob && !active && !paused;
                    return (
                      <tr key={m.id}>
                        <td style={{ maxWidth: 360 }}>
                          <b>{m.display_name}</b>
                          {isStrata && <span className="pill strata" style={{ marginLeft: 6 }}>{t('mod.strataBadge')}</span>}
                          {m.recommended && <span className="pill on" style={{ marginLeft: 6 }}>{t('mod.recommended')}</span>}
                          <div className="small muted" style={{ marginTop: 2 }}>{m.description}</div>
                          <div className="small muted" style={{ fontFamily: 'var(--mono)', wordBreak: 'break-all', marginTop: 2 }}>
                            {strata ? `strata · ${strata.family} / ${strata.model}` : `${gguf!.repo}/${gguf!.file_name}`}
                          </div>
                        </td>
                        <td className="n">{gguf ? gguf.params : '—'}</td>
                        <td className="n">{m.quant}</td>
                        <td className="n">
                          {strata ? `≈ ${fmtBytes(strata.size_bytes)}` : fmtBytes(m.size_bytes)}
                          {gguf && (
                            <div className="small muted" style={{ fontFamily: 'inherit' }}>≥ {gguf.min_ram_gb} GB / {t('mod.colRam')} {gguf.recommended_ram_gb} GB</div>
                          )}
                        </td>
                        <td>
                          {strata ? (
                            <div className="small" style={{ whiteSpace: 'nowrap' }}>
                              ≥ {strata.min_vram_gb} GB {t('mod.vram')}
                              {strata.min_ram_gb > 0 && (
                                <div className="small muted" style={{ fontFamily: 'inherit' }}>≥ {strata.min_ram_gb} GB {t('mod.ram')}</div>
                              )}
                            </div>
                          ) : (
                            <div className="rowflex" style={{ flexWrap: 'wrap', gap: 4 }}>
                              {gguf!.capabilities.map((c) => (
                                <span key={c} className="pill off" style={{ fontSize: 10 }}>{c}</span>
                              ))}
                            </div>
                          )}
                        </td>
                        <td className="n">{gguf ? gguf.license : '—'}</td>
                        <td style={{ minWidth: 150 }}>
                          {installed && !active && !paused && !failed ? (
                            <span className="pill on">{t('mod.installed')}</span>
                          ) : status ? (
                            <>
                              <span className={`pill ${status.cls}`}>{t(status.key)}</span>
                              {job && (active || paused || failed) && (
                                <div style={{ marginTop: 4 }}>
                                  <div style={{ height: 4, background: '#26292C' }}>
                                    <i style={{ display: 'block', height: '100%', width: `${pct}%`, background: 'var(--local)' }} />
                                  </div>
                                  <div className="small muted" style={{ marginTop: 3, fontFamily: 'var(--mono)', fontSize: 10 }}>
                                    {fmtBytes(job.downloaded_bytes)} / {fmtBytes(job.total_bytes)}
                                    {job.speed_bps > 0 ? ` · ${fmtSpeed(job.speed_bps)}` : ''}
                                    {job.eta_secs ? ` · ${fmtEta(job.eta_secs)}` : ''}
                                  </div>
                                  {job.file_name && (active || paused) && (
                                    <div className="small muted" style={{ marginTop: 2, fontSize: 10, wordBreak: 'break-all', maxWidth: 220 }}>
                                      {job.file_name}
                                    </div>
                                  )}
                                  {failed && job.error && (
                                    <div className="small" style={{ color: '#E08A78', marginTop: 3, wordBreak: 'break-word', maxWidth: 220 }}>
                                      {job.error}
                                    </div>
                                  )}
                                </div>
                              )}
                            </>
                          ) : (
                            <span className="pill off">—</span>
                          )}
                        </td>
                        <td>
                          <div className="rowflex" style={{ flexWrap: 'wrap', gap: 4 }}>
                            {active && (
                              <>
                                <button className="btn ghost" disabled={busy} onClick={() => pauseDl(m)} style={{ fontSize: 11, padding: '4px 9px' }}>
                                  {t('mod.pause')}
                                </button>
                                <button className="btn ghost" disabled={busy} onClick={() => cancelDl(m)} style={{ fontSize: 11, padding: '4px 9px' }}>
                                  {t('mod.cancel')}
                                </button>
                              </>
                            )}
                            {paused && (
                              <>
                                <button className="btn amber" disabled={busy || hasActiveJob} onClick={() => startDl(m)} style={{ fontSize: 11, padding: '4px 9px' }}>
                                  {t('mod.resume')}
                                </button>
                                <button className="btn ghost" disabled={busy} onClick={() => cancelDl(m)} style={{ fontSize: 11, padding: '4px 9px' }}>
                                  {t('mod.cancel')}
                                </button>
                              </>
                            )}
                            {failed && (
                              <>
                                <button className="btn amber" disabled={busy || blocked} onClick={() => startDl(m)} style={{ fontSize: 11, padding: '4px 9px' }}>
                                  {t('mod.resume')}
                                </button>
                                <button className="btn ghost" disabled={busy} onClick={() => cancelDl(m)} style={{ fontSize: 11, padding: '4px 9px' }}>
                                  {t('mod.cancel')}
                                </button>
                              </>
                            )}
                            {!installed && !active && !paused && !failed && (
                              <button className="btn amber" disabled={busy || blocked} onClick={() => startDl(m)} style={{ fontSize: 11, padding: '4px 9px' }}>
                                {busy ? t('mod.downloading') : t('mod.download')}
                              </button>
                            )}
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
      </div>
      </div>
    </section>
  );
}
