import { useCallback, useEffect, useRef, useState } from 'react';
import { translate, type I18nKey } from './i18n';
import CopyButton from './CopyButton';
import {
  fetchCatalog,
  fetchConfig,
  fetchEngines,
  fetchModels,
  fetchSnapshot,
  fetchStrata,
  fetchTailscale,
  installStrata,
  pickFile,
  postAction,
  saveConfig,
  selectModel,
  startDownload,
  type CatalogItem,
  type CatalogView,
  type DownloadJob,
  type EngineProbe,
  type LocalModel,
  type ModelScan,
  type StrataCatalogItem,
  type StrataProbe,
  type TailscaleStatus,
} from './api';
import InstallProgressBar, { isInstallActive, useInstallProgressMap } from './InstallProgress';
import { useEngineInstallPrompt } from './useEngineInstallPrompt';
import type { Page, ServiceSnapshot, Lang } from './types';

type Step = 1 | 2 | 3 | 4;
type ItemKey = 'deps' | 'engine' | 'download' | 'verify' | 'start' | 'selfCheck';
type ItemState = 'wait' | 'run' | 'done' | 'fail';
type Access = 'local' | 'remote';

type Choice =
  | { key: string; kind: 'local'; title: string; sub: string; local: LocalModel }
  | { key: string; kind: 'strata'; title: string; sub: string; item: StrataCatalogItem; local?: LocalModel }
  | { key: string; kind: 'gguf'; title: string; sub: string; item: CatalogItem; local?: LocalModel };

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  onCopy: (value: string) => void;
  onToast: (msg: string) => void;
  onSnapshot: (s: ServiceSnapshot) => void;
  onDone: (page?: Page) => void;
}

const EMPTY_PREP: Record<ItemKey, ItemState> = {
  deps: 'wait',
  engine: 'wait',
  download: 'wait',
  verify: 'wait',
  start: 'wait',
  selfCheck: 'wait',
};

function fmtBytes(bytes: number | null | undefined): string {
  if (!bytes || bytes <= 0) return '—';
  const gb = bytes / 1_073_741_824;
  if (gb >= 1) return `${gb.toFixed(2)} GB`;
  const mb = bytes / 1_048_576;
  return `${mb.toFixed(mb >= 100 ? 0 : 1)} MB`;
}

function normPath(p: string): string {
  return p.replace(/\\/g, '/').replace(/\/+/g, '/').toLowerCase();
}

function isInstalledChoice(c: Choice): boolean {
  if (c.kind === 'local') return true;
  if (c.local) return true;
  return c.item.installed;
}

function matchesLocal(c: Choice, locals: LocalModel[]): LocalModel | undefined {
  if (c.kind === 'local') return locals.find((m) => m.id === c.local.id) ?? c.local;
  if (c.kind === 'strata') {
    const hay = c.item.id.toLowerCase();
    const model = c.item.model.toLowerCase();
    return locals.find((m) => {
      const nm = m.name.toLowerCase();
      return (
        m.format === 'strata' &&
        (nm === model ||
          nm.endsWith(`-${model}`) ||
          m.name === c.item.display_name ||
          nm.includes(hay))
      );
    });
  }
  const target = normPath(c.item.dest_path);
  const file = c.item.file_name.toLowerCase();
  return locals.find(
    (m) =>
      m.format === 'gguf' &&
      (normPath(m.path) === target || normPath(m.path).endsWith(`/${file}`) || m.name === c.item.display_name),
  );
}

function itemOf(cat: CatalogView | null, c: Choice): StrataCatalogItem | CatalogItem | null {
  if (!cat || c.kind === 'local') return null;
  if (c.kind === 'strata') return (cat.strata_models ?? []).find((x) => x.id === c.item.id) ?? null;
  return cat.models.find((x) => x.id === c.item.id) ?? null;
}

function sleep(ms: number) {
  return new Promise((resolve) => window.setTimeout(resolve, ms));
}

export default function Onboarding({ snapshot, lang, onCopy, onToast, onSnapshot, onDone }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [step, setStep] = useState<Step>(1);
  const [strata, setStrata] = useState<StrataProbe | null>(null);
  const [engines, setEngines] = useState<EngineProbe[]>([]);
  const [ts, setTs] = useState<TailscaleStatus | null>(null);
  const [catalog, setCatalog] = useState<CatalogView | null>(null);
  const [scan, setScan] = useState<ModelScan | null>(null);
  const [loading, setLoading] = useState(true);
  const [choiceKey, setChoiceKey] = useState('');
  const [access, setAccess] = useState<Access>('local');
  const [prep, setPrep] = useState<Record<ItemKey, ItemState>>(EMPTY_PREP);
  const [prepErr, setPrepErr] = useState<Partial<Record<ItemKey, string>>>({});
  const [dlJob, setDlJob] = useState<DownloadJob | null>(null);
  const [started, setStarted] = useState(false);
  const [running, setRunning] = useState(false);
  const [done, setDone] = useState(false);
  const aliveRef = useRef(true);
  const runRef = useRef(0);
  const progress = useInstallProgressMap();
  const installingStrata = isInstallActive(progress.strata);
  const strataPhase = progress.strata?.phase ?? null;
  const strataUpdatedAt = progress.strata?.updated_at ?? 0;

  const loadAll = useCallback(async () => {
    const [st, en, tss, cat, sc] = await Promise.all([
      fetchStrata(),
      fetchEngines(),
      fetchTailscale(),
      fetchCatalog(),
      fetchModels(),
    ]);
    if (!aliveRef.current) return;
    setStrata(st);
    setEngines(en ?? []);
    setTs(tss);
    setCatalog(cat);
    setScan(sc);
    setLoading(false);
  }, []);

  useEffect(() => {
    aliveRef.current = true;
    void loadAll();
    return () => {
      aliveRef.current = false;
      runRef.current += 1;
    };
  }, [loadAll]);

  useEffect(() => {
    if (strataPhase === 'done' || strataPhase === 'failed') void loadAll();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [strataPhase, strataUpdatedAt]);

  const { askBeforeInstall, dialog: engineInstallDialog } = useEngineInstallPrompt(lang, onToast);

  const installRuntime = async () => {
    if (installingStrata) return;
    await askBeforeInstall('Strata', true, async () => {
      const res = await installStrata();
      if (!res.ok && res.error) onToast(`${t('rem.installFail')}${lang === 'zh' ? '：' : ': '}${res.error}`);
    });
  };

  const locals = scan?.models ?? [];
  const choices: Choice[] = [];
  const used = new Set<string>();
  for (const item of catalog?.strata_models ?? []) {
    const local = matchesLocal({ key: '', kind: 'strata', title: '', sub: '', item }, locals);
    if (local) used.add(local.id);
    choices.push({
      key: `strata:${item.id}`,
      kind: 'strata',
      title: `${item.display_name} · ${item.quant}`,
      sub: t('ob.modelMeta', { size: fmtBytes(item.size_bytes), mem: item.min_ram_gb, ctx: '—' }),
      item,
      local,
    });
  }
  for (const item of catalog?.models ?? []) {
    const local = matchesLocal({ key: '', kind: 'gguf', title: '', sub: '', item }, locals);
    if (local) used.add(local.id);
    choices.push({
      key: `gguf:${item.id}`,
      kind: 'gguf',
      title: `${item.display_name} · ${item.quant}`,
      sub: t('ob.modelMeta', {
        size: fmtBytes(item.size_bytes),
        mem: item.min_ram_gb,
        ctx: item.context_length ? `${Math.round(item.context_length / 1024)}k` : '—',
      }),
      item,
      local,
    });
  }
  for (const m of locals) {
    if (used.has(m.id)) continue;
    choices.push({
      key: `local:${m.id}`,
      kind: 'local',
      title: m.name,
      sub: `${fmtBytes(m.size_bytes)} · ${m.quant ?? m.format}`,
      local: m,
    });
  }
  choices.sort((a, b) => {
    const rank = (c: Choice) => (isInstalledChoice(c) ? 0 : 1);
    const ra = rank(a);
    const rb = rank(b);
    if (ra !== rb) return ra - rb;
    const rec = (c: Choice) => (c.kind !== 'local' && c.item.recommended ? 0 : 1);
    return rec(a) - rec(b);
  });
  const selected: Choice | undefined =
    choices.find((c) => c.key === choiceKey) ??
    choices.find((c) => isInstalledChoice(c)) ??
    choices.find((c) => c.kind !== 'local' && c.item.recommended) ??
    choices[0];

  const strataReady = !!strata?.available;
  const anyEngine = strataReady || engines.some((e) => e.available);
  const tsReady = !!(ts?.installed && ts.running && ts.logged_in);

  const setItem = (k: ItemKey, state: ItemState, error?: string) => {
    setPrep((p) => ({ ...p, [k]: state }));
    if (error !== undefined) setPrepErr((e) => ({ ...e, [k]: error }));
  };

  const startPrep = async () => {
    const cur = selected;
    if (!cur) return;
    const run = ++runRef.current;
    setRunning(true);
    setDone(false);
    setPrep(EMPTY_PREP);
    setPrepErr({});
    setDlJob(null);
    const cancelled = () => runRef.current !== run || !aliveRef.current;
    const fail = (k: ItemKey, msg: string) => {
      setItem(k, 'fail', msg);
      setRunning(false);
    };

    setItem('deps', 'run');
    const st = await fetchStrata();
    if (cancelled()) return;
    setStrata(st);
    const en = (await fetchEngines()) ?? [];
    if (cancelled()) return;
    setEngines(en);
    if (!st?.available && !en.some((e) => e.available)) return fail('deps', t('ob.runtimeMissing'));
    setItem('deps', 'done');

    setItem('engine', 'run');
    if (!en.some((e) => e.available)) return fail('engine', t('ob.engineMissing'));
    setItem('engine', 'done');

    setItem('download', 'run');
    let localMatch: LocalModel | undefined = matchesLocal(cur, locals);
    if (!localMatch) {
      const cat0 = await fetchCatalog();
      if (cancelled()) return;
      if (cat0) setCatalog(cat0);
      const item0 = itemOf(cat0 ?? catalog, cur);
      if (item0 && (item0.installed || item0.job?.state === 'ready')) {
        const sc0 = await fetchModels();
        if (cancelled()) return;
        if (sc0) setScan(sc0);
        localMatch = matchesLocal(cur, sc0?.models ?? []);
      }
      if (!localMatch) {
        const activeStates = ['queued', 'downloading', 'paused', 'verifying', 'installing'];
        if (item0 && !(item0.job && activeStates.includes(item0.job.state))) {
          const r = await startDownload(item0.id);
          if (cancelled()) return;
          if (!r.ok) return fail('download', t('ob.downloadFail', { error: r.error ?? 'start' }));
        }
        const deadline = Date.now() + 2 * 60 * 60 * 1000;
        while (Date.now() < deadline) {
          await sleep(1000);
          if (cancelled()) return;
          const cat = await fetchCatalog();
          if (cancelled()) return;
          if (cat) setCatalog(cat);
          const item = itemOf(cat ?? catalog, cur);
          const job = item?.job ?? null;
          setDlJob(job);
          if (item?.installed || job?.state === 'ready') {
            const sc = await fetchModels();
            if (cancelled()) return;
            if (sc) setScan(sc);
            localMatch = matchesLocal(cur, sc?.models ?? []);
            if (localMatch) break;
          } else if (job?.state === 'failed' || job?.state === 'cancelled') {
            return fail('download', t('ob.downloadFail', { error: job.error ?? job.state }));
          }
        }
        if (!localMatch) return fail('download', t('ob.downloadFail', { error: 'model file not found' }));
      }
    }
    setItem('download', 'done');

    setItem('verify', 'run');
    let chosen: LocalModel | undefined = localMatch;
    if (!chosen) {
      const sc = await fetchModels();
      if (cancelled()) return;
      if (sc) setScan(sc);
      chosen = matchesLocal(cur, sc?.models ?? []);
    }
    if (!chosen) return fail('verify', t('ob.downloadFail', { error: 'model file not found' }));
    const selRes = await selectModel(chosen.id);
    if (cancelled()) return;
    if (!selRes.ok) return fail('verify', selRes.error ?? 'select failed');
    if (selRes.data) onSnapshot(selRes.data);
    setItem('verify', 'done');

    setItem('start', 'run');
    let snap = await fetchSnapshot();
    if (cancelled()) return;
    if (snap) onSnapshot(snap);
    if (snap?.state !== 'available') {
      const startRes = await postAction('/api/service/start');
      if (cancelled()) return;
      if (startRes.data) onSnapshot(startRes.data);
      if (!startRes.ok) return fail('start', startRes.error ?? t('svc.unavailableTitle'));
      const deadline = Date.now() + 6 * 60 * 1000;
      while (Date.now() < deadline) {
        await sleep(1200);
        if (cancelled()) return;
        const next = await fetchSnapshot();
        if (next) {
          snap = next;
          onSnapshot(next);
        }
        if (snap?.state === 'available') break;
        if (snap && (snap.state === 'unavailable' || snap.state === 'stopped')) {
          return fail('start', snap.error ?? t('svc.unavailableTitle'));
        }
      }
      if (snap?.state !== 'available') return fail('start', snap?.error ?? t('svc.unavailableTitle'));
    }
    setItem('start', 'done');

    setItem('selfCheck', 'run');
    const base = snap?.local_base_url ?? snapshot.local_base_url;
    let ok = false;
    if (base) {
      try {
        const r = await fetch(`${base}/models`);
        ok = r.ok;
      } catch {
        ok = false;
      }
    }
    if (cancelled()) return;
    if (!ok) return fail('selfCheck', t('conn.verifyOffline'));
    if (access === 'remote' && tsReady) {
      const rr = await postAction('/api/remote', { enabled: true });
      if (cancelled()) return;
      if (rr.data) onSnapshot(rr.data);
    }
    setItem('selfCheck', 'done');
    setRunning(false);
    setDone(true);
    onToast(t('toast.ready'));
  };

  useEffect(() => {
    if (step !== 4 || started || !selected) return;
    setStarted(true);
    void startPrep();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [step, started, selected?.key]);

  const step2Next = async () => {
    if (!selected) return;
    if (selected.kind !== 'local' && !isInstalledChoice(selected)) {
      void startDownload(selected.item.id);
    }
    setStep(3);
  };

  const useExistingFile = async () => {
    const picked = await pickFile();
    if (!picked.ok || !picked.path) {
      if (!picked.ok && picked.error) onToast(picked.error);
      return;
    }
    const cfg = await fetchConfig();
    if (!cfg) return;
    const filePath = picked.path;
    const base = filePath.split(/[\\/]/).pop() ?? filePath;
    const name = base.replace(/\.(gguf|safetensors)$/i, '');
    const res = await saveConfig({ ...cfg, model_path: filePath, model_name: name, model_id: '', model_profile: '' });
    if (!res.ok) {
      onToast(t('toast.saveFailed', { error: res.error ?? 'unknown' }));
      return;
    }
    if (res.data) onSnapshot(res.data);
    const sc = await fetchModels();
    if (sc) setScan(sc);
    const found = (sc?.models ?? []).find((m) => normPath(m.path) === normPath(filePath));
    if (found) setChoiceKey(`local:${found.id}`);
  };

  const finish = (page?: Page) => {
    runRef.current += 1;
    onDone(page);
  };

  const steps: { n: Step; key: I18nKey }[] = [
    { n: 1, key: 'ob.stepCheck' },
    { n: 2, key: 'ob.stepModel' },
    { n: 3, key: 'ob.stepAccess' },
    { n: 4, key: 'ob.stepStart' },
  ];

  const gpuText = snapshot.gpu?.gpus?.length
    ? snapshot.gpu.gpus.map((g) => `${g.name} · ${(g.vram_total_mb / 1024).toFixed(0)} GB`).join(' / ')
    : t('ob.noGpu');

  const prepRows: { k: ItemKey; label: string }[] = [
    { k: 'deps', label: t('ob.prepDeps') },
    { k: 'engine', label: t('ob.prepEngine') },
    { k: 'download', label: t('ob.prepModel') },
    { k: 'verify', label: t('ob.prepVerify') },
    { k: 'start', label: t('ob.prepStart') },
    { k: 'selfCheck', label: t('ob.prepSelfCheck') },
  ];
  const stateKey = (s: ItemState): I18nKey =>
    s === 'run' ? 'ob.stateRun' : s === 'done' ? 'ob.stateDone' : s === 'fail' ? 'ob.stateFail' : 'ob.stateWait';
  const stateCls = (s: ItemState) => (s === 'run' ? 'warn' : s === 'done' ? 'on' : s === 'fail' ? 'err' : 'off');

  const localBase = snapshot.local_base_url || 'http://127.0.0.1:18400/v1';
  const localRoot = localBase.replace(/\/v1$/, '');

  return (
    <section className="ob" id="screen-onboarding">
      <div className="ob-head">
        <div className="brand">
          <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
            <path d="M8 0.8 L9.4 6.6 L15.2 8 L9.4 9.4 L8 15.2 L6.6 9.4 L0.8 8 L6.6 6.6 Z" fill="#F0A94A" />
          </svg>
          <b>FineStar</b>
        </div>
        <span className="ob-machine">
          {t('ob.machine')} · {snapshot.platform} · {snapshot.host_name}
          {snapshot.gpu?.gpus?.length ? ` · ${snapshot.gpu.gpus[0].name}` : ''}
        </span>
        <div className="spacer" />
        <button className="btn ghost sm" onClick={() => finish('overview')}>
          {t('ob.skip')}
        </button>
      </div>
      <div className="ob-body">
        <ol className="ob-steps">
          {steps.map((s) => (
            <li key={s.n} className={`${step === s.n ? 'on' : ''}${step > s.n ? ' done' : ''}`}>
              <span className="ob-num">{s.n}</span>
              <span>{t(s.key)}</span>
            </li>
          ))}
        </ol>
        <div className="ob-panel">
          {step === 1 && (
            <>
              <h2 className="ob-title">{t('ob.stepCheck')}</h2>
              {loading ? (
                <div className="small muted">{t('ob.loading')}</div>
              ) : (
                <div className="ob-list">
                  <div className="kv"><span className="k">{t('ob.machine')}</span><span className="v">{snapshot.platform} · {snapshot.host_name}</span></div>
                  <div className="kv"><span className="k">{t('ob.gpu')}</span><span className="v">{gpuText}</span></div>
                  <div className="kv">
                    <span className="k">{t('ob.runtime')}</span>
                    <span className="v" style={{ color: strataReady ? 'var(--ok)' : 'var(--err)' }}>
                      {strataReady ? `${t('ob.runtimeOk')} · ${strata?.version ?? ''}` : `${t('ob.runtimeMissing')}${strata?.detail ? ` · ${strata.detail}` : ''}`}
                    </span>
                    {!strataReady && (
                      <button className="btn amber sm" disabled={installingStrata} onClick={installRuntime} style={{ flex: 'none' }}>
                        {installingStrata ? t('ob.stateRun') : t('ob.installRuntime')}
                      </button>
                    )}
                  </div>
                  {installingStrata && (
                    <div className="ob-installbar">
                      <InstallProgressBar component="strata" progress={progress} lang={lang} />
                    </div>
                  )}
                  {strataPhase === 'failed' && progress.strata?.error && (
                    <div className="small" style={{ color: 'var(--err)' }}>{progress.strata.error}</div>
                  )}
                  <div className="kv">
                    <span className="k">{t('ob.engine')}</span>
                    <span className="v" style={{ color: anyEngine ? 'var(--ok)' : 'var(--err)' }}>
                      {anyEngine ? `${t('ob.engineOk')} · ${engines.filter((e) => e.available).map((e) => `${e.label} ${e.version ?? ''}`.trim()).join(' / ') || 'Strata'}` : t('ob.engineMissing')}
                    </span>
                  </div>
                  <div className="note" style={{ margin: '8px 0 0', paddingTop: 8 }}>{t('ob.checkNote')}</div>
                </div>
              )}
            </>
          )}

          {step === 2 && (
            <>
              <h2 className="ob-title">{t('ob.modelTitle')}</h2>
              {choices.length === 0 ? (
                <div className="pb small muted">{loading ? t('ob.loading') : t('ob.noModels')}</div>
              ) : (
                <div className="ob-models">
                  {choices.map((c) => {
                    const installed = isInstalledChoice(c);
                    return (
                      <button
                        key={c.key}
                        className={`ob-model${selected?.key === c.key ? ' on' : ''}`}
                        onClick={() => setChoiceKey(c.key)}
                      >
                        <span className="ob-radio" />
                        <span className="ob-model-main">
                          <span className="ob-model-title">
                            {c.title}
                            {installed && <span className="pill on">{t('ob.modelInstalled')}</span>}
                          </span>
                          <span className="small muted">{c.sub}</span>
                        </span>
                      </button>
                    );
                  })}
                </div>
              )}
              <div style={{ marginTop: 8 }}>
                <button className="btn ghost sm" onClick={useExistingFile}>
                  {t('ob.useExisting')}
                </button>
              </div>
            </>
          )}

          {step === 3 && (
            <>
              <h2 className="ob-title">{t('ob.accessTitle')}</h2>
              <div className="ob-access">
                <button className={`ob-model${access === 'local' ? ' on' : ''}`} onClick={() => setAccess('local')}>
                  <span className="ob-radio" />
                  <span className="ob-model-main">
                    <span className="ob-model-title">{t('ob.accessLocal')}</span>
                    <span className="small muted">{t('ob.accessLocalHint')}</span>
                  </span>
                </button>
                <button className={`ob-model${access === 'remote' ? ' on' : ''}`} onClick={() => setAccess('remote')}>
                  <span className="ob-radio" />
                  <span className="ob-model-main">
                    <span className="ob-model-title">{t('ob.accessRemote')}</span>
                    <span className="small muted">{t('ob.accessRemoteHint')}</span>
                  </span>
                </button>
              </div>
              {access === 'remote' && !tsReady && (
                <div className="ob-warn">
                  <div>{t('ob.remoteNotReady')}</div>
                  <div className="small muted" style={{ marginTop: 4 }}>
                    {ts ? `${ts.installed ? `${t('rem.tsRunning')}: ${ts.running ? 'Running' : 'Stopped'}` : t('rem.tsMissing')}${ts.detail ? ` · ${ts.detail}` : ''}` : '—'}
                  </div>
                  <button className="btn ghost sm" onClick={() => setAccess('local')} style={{ marginTop: 8 }}>
                    {t('ob.later')}
                  </button>
                </div>
              )}
              {access === 'remote' && tsReady && (
                <div className="small muted" style={{ marginTop: 10 }}>
                  Tailscale · {ts?.dns_name ?? '—'} · {ts?.ipv4 ?? '—'}
                </div>
              )}
            </>
          )}

          {step === 4 && (
            <>
              {done ? (
                <div className="ob-done">
                  <h2 className="ob-title">{t('ob.doneTitle')}</h2>
                  <div className="kv"><span className="k">{t('ob.localRoot')}</span><span className="v" style={{ fontFamily: 'var(--mono)' }}>{localRoot}</span><CopyButton lang={lang} onClick={() => onCopy(localRoot)} /></div>
                  <div className="kv"><span className="k">{t('ob.openaiBase')}</span><span className="v" style={{ fontFamily: 'var(--mono)' }}>{localBase}</span><CopyButton lang={lang} onClick={() => onCopy(localBase)} /></div>
                  <div className="small" style={{ color: 'var(--ok)', marginTop: 8 }}>{t('ob.doneNoKey')}</div>
                  {snapshot.remote_base_url && (
                    <div className="small muted" style={{ marginTop: 6, display: 'flex', alignItems: 'center', gap: 6 }}>
                      <span style={{ minWidth: 0 }}>{t('ob.remoteReady', { url: snapshot.remote_base_url.replace(/\/v1$/, '') })}</span>
                      <CopyButton lang={lang} onClick={() => onCopy(snapshot.remote_base_url!.replace(/\/v1$/, ''))} />
                    </div>
                  )}
                  <div className="ob-done-acts">
                    <button className="btn amber" onClick={() => onCopy(localBase)}>{t('ob.copyBase')}</button>
                    <button className="btn ghost" onClick={() => finish('connect')}>{t('ob.viewConnect')}</button>
                    <button className="btn ghost" onClick={() => finish('overview')}>{t('ob.finish')}</button>
                  </div>
                </div>
              ) : (
                <>
                  <h2 className="ob-title">{t('ob.prepTitle')}</h2>
                  <div className="ob-checklist">
                    {prepRows.map((row) => (
                      <div key={row.k} className="ob-check-row">
                        <span className="ob-check-label">{row.label}</span>
                        <span className={`pill ${stateCls(prep[row.k])}`}>{t(stateKey(prep[row.k]))}</span>
                        {row.k === 'download' && prep.download === 'run' && dlJob && (
                          <span className="small muted ob-check-meta">
                            {t('ob.dlProgress', {
                              done: fmtBytes(dlJob.downloaded_bytes),
                              total: fmtBytes(dlJob.total_bytes),
                              speed: fmtBytes(dlJob.speed_bps),
                            })}
                          </span>
                        )}
                        {prepErr[row.k] && (
                          <span className="small ob-check-err">{prepErr[row.k]}</span>
                        )}
                      </div>
                    ))}
                  </div>
                  {prep.download === 'run' && dlJob && dlJob.total_bytes > 0 && (
                    <div className="vset-prog" style={{ marginTop: 8 }}>
                      <i style={{ width: `${Math.min(100, Math.round((dlJob.downloaded_bytes / dlJob.total_bytes) * 100))}%` }} />
                    </div>
                  )}
                  {prep.deps === 'run' && installingStrata && (
                    <div className="ob-installbar" style={{ marginTop: 8 }}>
                      <InstallProgressBar component="strata" progress={progress} lang={lang} />
                    </div>
                  )}
                </>
              )}
            </>
          )}

          <div className="ob-foot">
            {step === 1 && (
              <>
                <div className="spacer" />
                <button className="btn amber" disabled={loading} onClick={() => setStep(2)}>{t('ob.next')}</button>
              </>
            )}
            {step === 2 && (
              <>
                <button className="btn ghost" onClick={() => setStep(1)}>{t('ob.prev')}</button>
                <div className="spacer" />
                <button className="btn amber" disabled={!selected} onClick={step2Next}>{t('ob.downloadNext')}</button>
              </>
            )}
            {step === 3 && (
              <>
                <button className="btn ghost" onClick={() => setStep(2)}>{t('ob.prev')}</button>
                <div className="spacer" />
                <button className="btn amber" onClick={() => setStep(4)}>{t('ob.next')}</button>
              </>
            )}
            {step === 4 && !done && (
              <>
                <button
                  className="btn ghost"
                  disabled={running}
                  onClick={() => { setStarted(false); setStep(2); }}
                >
                  {t('ob.chooseOther')}
                </button>
                <div className="spacer" />
                {!running && (
                  <button className="btn amber" onClick={() => { setStarted(true); void startPrep(); }}>
                    {t('ob.retry')}
                  </button>
                )}
              </>
            )}
            {step === 4 && done && (
              <>
                <button className="btn ghost" onClick={() => finish('overview')}>{t('ob.skip')}</button>
                <div className="spacer" />
              </>
            )}
          </div>
        </div>
      </div>
      {engineInstallDialog}
    </section>
  );
}
