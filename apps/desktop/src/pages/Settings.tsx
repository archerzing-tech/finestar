import { useEffect, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import {
  applyAppUpdate,
  checkAppUpdate,
  fetchAccel,
  fetchConfig,
  fetchEngines,
  fetchStrata,
  fetchTailscale,
  fetchUpdates,
  installEngine,
  installStrata as installStrataApi,
  installTailscale,
  pickFile,
  pickFolder,
  postAction,
  rotateApiKey,
  saveConfig,
  setAutostart,
  showApiKey,
  type AccelInfo,
  type AppConfig,
  type AppUpdateInfo,
  type EngineProbe,
  type StrataProbe,
  type TailscaleStatus,
  type UpdatesInfo,
} from '../api';
import InstallProgressBar, { isInstallActive, refreshInstallProgress, useInstallProgressMap } from '../InstallProgress';
import CopyButton from '../CopyButton';
import Select from '../Select';
import type { Lang, Page, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  demo: boolean;
  onLang: (lang: Lang) => void;
  onToast: (msg: string) => void;
  onCopy: (value: string) => void;
  onSnapshot: (s: ServiceSnapshot) => void;
  onStart: () => void;
  onStop: () => void;
  onGo: (page: Page) => void;
}

const ARGS_HINT = 'serve --profile {profile} --host 127.0.0.1 --port {port}';

export default function Settings({ snapshot, lang, demo, onLang, onToast, onCopy, onSnapshot, onStart, onStop, onGo }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [cfg, setCfg] = useState<AppConfig | null>(null);
  const [argsText, setArgsText] = useState('');
  const [saving, setSaving] = useState(false);
  const [strata, setStrata] = useState<StrataProbe | null>(null);
  const [engines, setEngines] = useState<EngineProbe[]>([]);
  const [ts, setTs] = useState<TailscaleStatus | null>(null);
  const [revealed, setRevealed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [updates, setUpdates] = useState<UpdatesInfo | null>(null);
  const [accel, setAccel] = useState<AccelInfo | null>(null);
  const [appUpdate, setAppUpdate] = useState<AppUpdateInfo | null>(null);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateStatus, setUpdateStatus] = useState('');
  const tsProgress = useInstallProgressMap();
  const strataProgress = tsProgress;
  const installingTs = isInstallActive(tsProgress.tailscale);
  const installingStrata = isInstallActive(tsProgress.strata);
  const installingLlama = isInstallActive(tsProgress.llamacpp);
  const llamaPhase = tsProgress.llamacpp?.phase ?? null;
  const llamaUpdatedAt = tsProgress.llamacpp?.updated_at ?? 0;
  const tsPhase = tsProgress.tailscale?.phase ?? null;
  const tsUpdatedAt = tsProgress.tailscale?.updated_at ?? 0;
  const strataPhase = tsProgress.strata?.phase ?? null;
  const strataUpdatedAt = tsProgress.strata?.updated_at ?? 0;

  useEffect(() => {
    if (demo) return;
    fetchConfig().then((c) => {
      if (c) {
        setCfg(c);
        setArgsText(c.strata_args.join(' '));
      }
    });
    fetchAccel().then(setAccel);
    fetchStrata().then(setStrata);
    fetchEngines().then((list) => list && setEngines(list));
    fetchTailscale().then(setTs);
    fetchUpdates().then(setUpdates);
    checkAppUpdate().then(setAppUpdate);
  }, [demo]);

  const checkUpdate = async () => {
    if (demo) return;
    setCheckingUpdate(true);
    setUpdateStatus('');
    const info = await checkAppUpdate();
    setAppUpdate(info);
    setCheckingUpdate(false);
  };

  const installUpdate = async () => {
    if (demo || installingUpdate) return;
    setInstallingUpdate(true);
    setUpdateStatus(t('upd.staging'));
    const res = await applyAppUpdate();
    if (!res.ok) {
      setInstallingUpdate(false);
      setUpdateStatus(`${t('upd.failed')}${res.error ? `: ${res.error}` : ''}`);
      onToast(`${t('upd.failed')}${res.error ? `: ${res.error}` : ''}`);
      return;
    }
    setUpdateStatus(t('upd.restarting'));
    window.setTimeout(() => {
      const tauri = (window as unknown as { __TAURI__?: { window?: { getCurrentWindow?: () => { close: () => void } } } }).__TAURI__;
      const win = tauri?.window?.getCurrentWindow?.();
      if (win) win.close();
      else window.close();
    }, 600);
  };

  useEffect(() => {
    if (demo) return;
    if (llamaPhase === 'done' || llamaPhase === 'failed') {
      fetchEngines().then((list) => list && setEngines(list));
      fetchConfig().then((c) => c && setCfg(c));
    }
  }, [demo, llamaPhase, llamaUpdatedAt, strataPhase, strataUpdatedAt]);

  const update = <K extends keyof AppConfig>(key: K, value: AppConfig[K]) => {
    setCfg((prev) => (prev ? { ...prev, [key]: value } : prev));
  };

  const save = async () => {
    if (!cfg) return;
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setSaving(true);
    const next: AppConfig = {
      ...cfg,
      strata_args: argsText.split(/\s+/).filter(Boolean),
      local_port: Number(cfg.local_port) || 18400,
      remote_ingress_port: Number(cfg.remote_ingress_port) || 18401,
      serve_port: Number(cfg.serve_port) || 8443,
      startup_timeout_secs: Number(cfg.startup_timeout_secs) || 300,
    };
    const res = await saveConfig(next);
    setSaving(false);
    if (res.ok) {
      if (next.language !== lang) onLang(next.language === 'en' ? 'en' : 'zh');
      if (res.data) onSnapshot(res.data);
      onToast(t('set.saved'));
      fetchStrata().then(setStrata);
    } else {
      onToast(t('toast.saveFailed', { error: res.error ?? 'unknown' }));
    }
  };

  const toggleKey = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setBusy(true);
    const res = await postAction('/api/apikey', { action: snapshot.api_key_required ? 'disable' : 'enable' });
    setBusy(false);
    setRevealed(null);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(res.error);
  };

  const rotate = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const res = await rotateApiKey();
    if (res.ok && res.key) {
      setRevealed(res.key);
      onToast(t('conn.keyRotated'));
      const snap = await postAction('/api/apikey', { action: 'status' });
      if (snap.data) onSnapshot(snap.data);
    } else if (res.error) {
      onToast(res.error);
    }
  };

  const reveal = async () => {
    if (revealed) {
      setRevealed(null);
      return;
    }
    if (demo) {
      setRevealed('fsk_demo_key_not_real');
      return;
    }
    const key = await showApiKey();
    if (key) setRevealed(key);
  };

  const toggleBootApp = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setBusy(true);
    const res = await setAutostart(!snapshot.autostart_app);
    setBusy(false);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(res.error);
  };

  const togglePreTune = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const current = await fetchConfig();
    if (!current) return;
    setBusy(true);
    const next = { ...current, tune_before_start: !(current.tune_before_start ?? false) };
    const res = await saveConfig(next);
    setBusy(false);
    if (res.ok) setCfg(next);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(t('toast.saveFailed', { error: res.error }));
  };

  const toggleBootService = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const current = await fetchConfig();
    if (!current) return;
    setBusy(true);
    const res = await saveConfig({ ...current, autostart_service: !snapshot.autostart_service });
    setBusy(false);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(t('toast.saveFailed', { error: res.error }));
  };

  useEffect(() => {
    if (demo) return;
    if (tsPhase === 'done' || tsPhase === 'failed') {
      const refresh = () => {
        fetchTailscale().then(setTs);
        fetchUpdates().then(setUpdates);
      };
      refresh();
      const t1 = window.setTimeout(refresh, 1500);
      const t2 = window.setTimeout(refresh, 4000);
      return () => {
        window.clearTimeout(t1);
        window.clearTimeout(t2);
      };
    }
  }, [demo, tsPhase, tsUpdatedAt]);

  useEffect(() => {
    if (demo) return;
    if (strataPhase === 'done' || strataPhase === 'failed') {
      fetchStrata().then(setStrata);
      fetchUpdates().then(setUpdates);
    }
  }, [demo, strataPhase, strataUpdatedAt]);

  const installTs = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (installingTs) return;
    const res = await installTailscale();
    await refreshInstallProgress();
    if (res.ok) {
      if (res.started) onToast(t('prog.startedHint'));
    } else {
      onToast(`${t('rem.installFail')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const installStrata = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (installingStrata) return;
    const res = await installStrataApi();
    await refreshInstallProgress();
    if (res.ok) {
      if (res.started) onToast(t('prog.startedHint'));
    } else {
      onToast(`${t('mod.installFail')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const installLlama = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (installingLlama) return;
    const res = await installEngine('llama.cpp');
    await refreshInstallProgress();
    if (res.ok) {
      if (res.started) onToast(t('prog.startedHint'));
    } else {
      onToast(`${t('mod.llamaInstallFail')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const pickModelsDir = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (!cfg) return;
    const res = await pickFolder(cfg.models_dir || undefined);
    if (res.ok && res.path) update('models_dir', res.path);
    else if (!res.ok && res.error) onToast(res.error);
  };

  const pickTsInstaller = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (!cfg) return;
    const res = await pickFile(cfg.tailscale_installer || undefined);
    if (res.ok && res.path) update('tailscale_installer', res.path);
    else if (!res.ok && res.error) onToast(res.error);
  };

  const copyDiag = () => {
    const text = [
      `FineStar ${snapshot.version} ${snapshot.host_name} ${snapshot.platform}`,
      `state=${snapshot.state} model=${snapshot.model_name} local=${snapshot.local_base_url}`,
      `strata=${strata ? `${strata.available ? 'ok' : 'missing'} ${strata.version ?? strata.detail ?? ''}` : 'unknown'}`,
      `tailscale=${ts ? `${ts.installed ? 'installed' : 'missing'} running=${ts.running} dns=${ts.dns_name ?? '-'}` : 'unknown'}`,
      `api_key=${snapshot.api_key_required ? 'required' : 'off'}`,
      `config=${cfg ? JSON.stringify({ ...cfg, internal_api_key: cfg.internal_api_key ? '***' : null }) : 'unknown'}`,
    ].join('\n');
    onCopy(text);
  };

  const running = snapshot.state === 'available';
  const starting = ['preparing', 'starting', 'loading_model'].includes(snapshot.state);
  const stopping = snapshot.state === 'stopping';
  const startPhase = snapshot.start_message || (snapshot.state === 'preparing'
    ? t('svc.phasePreparing')
    : snapshot.state === 'loading_model'
      ? t('svc.phaseLoading')
      : t('svc.startingTitle'));
  const strataReady = !!strata?.available;
  const llama = engines.find((e) => e.engine === 'llama.cpp');
  const maya = engines.find((e) => e.engine === 'maya');
  const anyEngineReady = strataReady || !!llama?.available || !!maya?.available;
  const modelReady = !!(cfg?.model_path?.trim() || snapshot.model_path);
  const serviceReady = anyEngineReady && modelReady;
  const svcBusy = starting || stopping;
  const startSecs = snapshot.start_elapsed_secs ?? 0;

  return (
    <section className="screen" id="screen-settings">
      <div className="pagehead">
        <h1>{t('set.title')}</h1>
        <span className="tag">SETTINGS · 01</span>
        <span className="sub">{t('set.sub')}</span>
        <div className="right">
          <CopyButton lang={lang} labelKey="set.copyDiag" onClick={copyDiag} />
        </div>
      </div>
      <div className="pagescroll">
      {demo && <div className="banner warn">{t('set.demoNote')}</div>}
      <div className="grid setup-grid">

        {/* Step 1 · dependencies */}
        <div className="panel setup-step" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <span className="stepnum">1</span>
            <h2>{t('set.stepDeps')}</h2>
            <span className="en">DEPENDENCIES</span>
            <div className="r">
              <span className={`pill ${anyEngineReady ? 'on' : 'warn'}`}>{anyEngineReady ? t('set.stepDone') : t('set.stepPending')}</span>
            </div>
          </div>
          <div>
            <div className="kv" style={{ flexWrap: 'wrap' }}>
              <span className="k">Strata</span>
              <span className="v" style={{ minWidth: 180, color: strata?.available ? (updates?.strata.update_available ? '#E6BF6E' : '#8FBF6A') : strata ? '#E08A78' : 'var(--ink-3)' }}>
                {strata
                  ? strata.available
                    ? `${t('set.strataOk')} · ${strata.version ?? ''}${updates?.strata.update_available ? ` · ${t('upd.available', { latest: updates.strata.latest ?? '' })}` : ''}`
                    : `${t('set.strataMissing')} · ${strata.detail ?? ''}`
                  : '—'}
              </span>
              {strata && !strata.available && (
                <button className="btn amber" disabled={installingStrata} onClick={installStrata} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installingStrata ? t('mod.installingStrata') : t('mod.installStrata')}
                </button>
              )}
              {strata?.available && (updates?.strata.update_available || installingStrata) && (
                <button className="btn amber" disabled={installingStrata} onClick={installStrata} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installingStrata ? t('upd.updating') : t('upd.update')}
                </button>
              )}
              {installingStrata && <InstallProgressBar component="strata" progress={strataProgress} lang={lang} />}
            </div>
            <div className="kv" style={{ flexWrap: 'wrap' }}>
              <span className="k">llama.cpp</span>
              <span className="v" style={{ minWidth: 180, color: llama?.available ? '#8FBF6A' : llama ? '#E08A78' : 'var(--ink-3)' }}>
                {llama
                  ? llama.available
                    ? `${t('set.engineOk')}${llama.version ? ` · ${llama.version}` : ''}`
                    : `${t('set.engineMissing')}${llama.detail ? ` · ${llama.detail}` : ''}`
                  : '—'}
              </span>
              {!llama?.available && (
                <button className="btn amber" disabled={installingLlama} onClick={installLlama} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installingLlama ? t('mod.installingLlama') : t('mod.installLlama')}
                </button>
              )}
              {llama?.available && (
                <button className="btn amber" disabled={installingLlama} onClick={installLlama} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installingLlama ? t('upd.updating') : t('upd.update')}
                </button>
              )}
              {installingLlama && <InstallProgressBar component="llamacpp" progress={tsProgress} lang={lang} />}
            </div>
            <div className="kv" style={{ flexWrap: 'wrap' }}>
              <span className="k" style={{ width: 112, display: 'flex', alignItems: 'center', gap: 6 }}>
                Maya
                <span className="pill off" style={{ fontSize: 9, padding: '0 4px' }}>{t('set.optional')}</span>
              </span>
              <span className="v" style={{ minWidth: 180, color: maya?.available ? '#8FBF6A' : maya ? '#E6BF6E' : 'var(--ink-3)' }}>
                {maya
                  ? maya.available
                    ? `${t('set.engineOk')}${maya.version ? ` · ${maya.version}` : ''}`
                    : `${t('set.engineMissing')} · ${t('set.mayaHint')}`
                  : t('set.mayaHint')}
              </span>
            </div>
            <div className="kv" style={{ flexWrap: 'wrap' }}>
              <span className="k" style={{ width: 112, display: 'flex', alignItems: 'center', gap: 6 }}>
                Tailscale
                <span className="pill off" style={{ fontSize: 9, padding: '0 4px' }}>{t('set.optional')}</span>
              </span>
              <span className="v" style={{ minWidth: 180, color: ts?.installed ? (updates?.tailscale.update_available ? '#E6BF6E' : ts.running ? '#8FBF6A' : '#E6BF6E') : ts ? '#E08A78' : 'var(--ink-3)' }}>
                {ts
                  ? `${ts.installed ? (ts.running ? 'Running' : 'Stopped') : t('rem.tsNotInstalled')}${ts.version ? ` · ${ts.version}` : ''}${ts.dns_name ? ` · ${ts.dns_name}` : ''}${ts.detail ? ` · ${ts.detail}` : ''}${updates?.tailscale.update_available ? ` · ${t('upd.available', { latest: updates.tailscale.latest ?? '' })}` : ''}`
                  : '—'}
              </span>
              {ts && !ts.installed && (
                <button className="btn amber" disabled={installingTs} onClick={installTs} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installingTs ? t('rem.installing') : t('rem.installBtn')}
                </button>
              )}
              {ts?.installed && (updates?.tailscale.update_available || installingTs) && (
                <button className="btn amber" disabled={installingTs} onClick={installTs} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installingTs ? t('upd.updating') : t('upd.update')}
                </button>
              )}
              {installingTs && <InstallProgressBar component="tailscale" progress={tsProgress} lang={lang} />}
            </div>
          </div>
          <div className="note" style={{ margin: '0 12px 8px', paddingTop: 6 }}>{t('set.depsNote')}</div>
        </div>

        {/* Step 2 · model */}
        <div className="panel setup-step" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <span className="stepnum">2</span>
            <h2>{t('set.stepModel')}</h2>
            <span className="en">MODEL</span>
            <div className="r">
              <span className={`pill ${modelReady ? 'on' : 'warn'}`}>{modelReady ? t('set.modelReady') : t('set.modelNotReady')}</span>
            </div>
          </div>
          {cfg ? (
            <>
              <div className={`setup-status ${modelReady ? 'ok' : 'warn'}`}>
                <i />
                <span>
                  {modelReady
                    ? t('set.modelReadyHint', {
                        model: cfg.model_name || snapshot.model_name || cfg.model_path || snapshot.model_path || '—',
                      })
                    : t('set.modelNotReadyHint')}
                </span>
              </div>
              <div className="formgrid settings-form model-step-form">
                <div className="field">
                  <label>{t('set.modelName')}</label>
                  <input type="text" value={cfg.model_name} onChange={(e) => update('model_name', e.target.value)} placeholder="qwen3.8-flash-next" />
                </div>
                <div className="field">
                  <label>{t('set.modelPath')}</label>
                  <input type="text" value={cfg.model_path} onChange={(e) => update('model_path', e.target.value)} placeholder="/models/qwen3.8-flash-next.gguf" />
                  <span className="hint">{t('set.modelPathHint')}</span>
                </div>
                <div className="field wide">
                  <label>{t('set.modelsDir')}</label>
                  <div className="rowflex" style={{ alignItems: 'stretch', flexWrap: 'nowrap' }}>
                    <input
                      type="text"
                      value={cfg.models_dir}
                      onChange={(e) => update('models_dir', e.target.value)}
                      placeholder={t('set.modelsDirPlaceholder')}
                      style={{ flex: 1, minWidth: 0 }}
                    />
                    <button className="btn ghost" type="button" onClick={pickModelsDir} style={{ flex: 'none', fontSize: 11, padding: '4px 10px' }}>
                      {t('set.browse')}
                    </button>
                    {cfg.models_dir && (
                      <button className="btn ghost" type="button" onClick={() => update('models_dir', '')} style={{ flex: 'none', fontSize: 11, padding: '4px 10px' }}>
                        {t('set.reset')}
                      </button>
                    )}
                  </div>
                  <span className="hint">{t('set.modelsDirHint')}</span>
                </div>
              </div>
              <div className="formactions">
                <button className={`btn ${modelReady ? 'amber' : 'ghost'}`} disabled={saving} onClick={save}>
                  {saving ? t('c.saving') : t('set.save')}
                </button>
                <button
                  className={`btn ${modelReady ? 'ghost' : 'amber cta-pulse'}`}
                  type="button"
                  onClick={() => onGo('models')}
                >
                  {t('set.goModels')}
                </button>
              </div>
            </>
          ) : (
            <div className="pb small muted" style={{ padding: 12 }}>
              {t('set.demoNote')}
            </div>
          )}
        </div>

        {/* Step 3 · start service */}
        <div className="panel setup-step" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <span className="stepnum">3</span>
            <h2>{t('set.stepStart')}</h2>
            <span className="en">START</span>
            <div className="r">
              <span className={`pill ${running ? 'good' : starting ? 'warn' : serviceReady ? 'warn' : 'off'}`}>
                {running ? t('state.running') : stopping ? t('svc.stoppingTitle') : starting ? startPhase : serviceReady ? t('state.stopped') : t('set.stepPending')}
              </span>
            </div>
          </div>
          <div>
            <div className="kv">
              <span className="k">{t('set.currentModel')}</span>
              <span className="v">
                {snapshot.model_name || '—'}
                {snapshot.model_path ? ` · ${snapshot.model_path}` : ''}
              </span>
            </div>
            <div className="kv">
              <span className="k">{t('set.bootApp')}</span>
              <span className="v" style={{ fontFamily: 'inherit', color: 'var(--ink-2)' }}>{t('set.bootAppHint')}</span>
              <button className={`sw${snapshot.autostart_app ? ' on' : ''}`} disabled={busy} onClick={toggleBootApp} aria-label={t('set.bootApp')}>
                <i />
              </button>
            </div>
            <div className="kv">
              <span className="k">{t('set.bootService')}</span>
              <span className="v" style={{ fontFamily: 'inherit', color: 'var(--ink-2)' }}>{t('set.bootServiceHint')}</span>
              <button className={`sw${snapshot.autostart_service ? ' on' : ''}`} disabled={busy} onClick={toggleBootService} aria-label={t('set.bootService')}>
                <i />
              </button>
            </div>
            <div className="kv">
              <span className="k">{t('set.preTune')}</span>
              <span className="v" style={{ fontFamily: 'inherit', color: 'var(--ink-2)' }}>{t('set.preTuneHint')}</span>
              <button className={`sw${(cfg?.tune_before_start ?? false) ? ' on' : ''}`} disabled={busy} onClick={togglePreTune} aria-label={t('set.preTune')}>
                <i />
              </button>
            </div>
          </div>
          <div className="formactions">
            <button
              className={`btn ${running ? 'ghost' : 'amber'}`}
              disabled={svcBusy || (!running && !serviceReady)}
              onClick={running ? onStop : onStart}
            >
              {stopping ? t('svc.stoppingTitle') : starting ? t('power.starting') : running ? t('set.stopService') : t('set.startService')}
            </button>
            <button className="btn ghost" type="button" onClick={() => onGo('overview')}>
              {t('set.goOverview')}
            </button>
            <span className="small" style={{ color: starting ? 'var(--warn)' : !serviceReady && !running ? 'var(--warn)' : 'var(--ink-3)' }}>
              {starting
                ? snapshot.start_message || t('set.startingWait', { secs: startSecs })
                : !serviceReady && !running
                  ? t(anyEngineReady ? 'set.needModel' : 'set.needDeps')
                  : t('set.startNote')}
            </span>
          </div>
        </div>

        {/* Advanced (collapsed by default) */}
        <details className="panel settings-advanced" style={{ gridColumn: 'span 12' }}>
          <summary>
            <span className="en">ADVANCED</span>
            <h2>{t('set.advanced')}</h2>
            <span className="small muted">{t('set.advancedNote')}</span>
          </summary>
          <div className="advanced-body">
            {cfg ? (
              <div className="formgrid settings-form">
                <div className="field">
                  <label>{t('set.upstream')}</label>
                  <input type="text" value={cfg.upstream_url} onChange={(e) => update('upstream_url', e.target.value)} placeholder="http://127.0.0.1:8080" />
                </div>
                <div className="field">
                  <label>{t('set.strataBin')}</label>
                  <input type="text" value={cfg.strata_bin} onChange={(e) => update('strata_bin', e.target.value)} placeholder="strata" />
                </div>
                <div className="field">
                  <label>{t('set.tailscaleBin')}</label>
                  <input type="text" value={cfg.tailscale_bin} onChange={(e) => update('tailscale_bin', e.target.value)} placeholder="tailscale" />
                </div>
                <div className="field">
                  <label>{t('set.localPort')}</label>
                  <input type="number" value={cfg.local_port} onChange={(e) => update('local_port', Number(e.target.value))} />
                </div>
                <div className="field">
                  <label>{t('set.remotePort')}</label>
                  <input type="number" value={cfg.remote_ingress_port} onChange={(e) => update('remote_ingress_port', Number(e.target.value))} />
                </div>
                <div className="field">
                  <label>{t('set.servePort')}</label>
                  <input type="number" value={cfg.serve_port} onChange={(e) => update('serve_port', Number(e.target.value))} />
                </div>
                <div className="field">
                  <label>{t('set.startupTimeout')}</label>
                  <input type="number" value={cfg.startup_timeout_secs} onChange={(e) => update('startup_timeout_secs', Number(e.target.value))} />
                </div>
                <div className="field">
                  <label>{t('set.language')}</label>
                  <Select
                    value={lang}
                    options={[
                      { value: 'zh', label: t('set.langZh') },
                      { value: 'en', label: t('set.langEn') },
                    ]}
                    onChange={(v) => onLang(v === 'en' ? 'en' : 'zh')}
                    ariaLabel={t('set.language')}
                  />
                </div>
                <div className="field wide">
                  <label>{t('set.strataArgs')}</label>
                  <textarea value={argsText} onChange={(e) => setArgsText(e.target.value)} placeholder={ARGS_HINT} rows={2} />
                </div>
              </div>
            ) : (
              <div className="pb small muted" style={{ padding: 12 }}>
                {t('set.demoNote')}
              </div>
            )}

            <div className="advanced-section">
              <div className="ph">
                <h2>{t('set.keyTitle')}</h2>
                <span className="en">AUTH</span>
                <div className="r">
                  <span className={`pill ${snapshot.api_key_required ? 'on' : 'off'}`}>{snapshot.api_key_required ? t('set.keyOn') : t('set.keyOff')}</span>
                </div>
              </div>
              <div className="pb" style={{ padding: '8px 12px' }}>
                <div className="small muted">{t('set.keyNote')}</div>
                <div className="small" style={{ marginTop: 4, fontFamily: 'var(--mono)', color: 'var(--ink-2)' }}>
                  {snapshot.api_key_preview ?? t('set.keyEmpty')}
                </div>
                {revealed && <div className="codeblock" style={{ margin: '8px 0 0' }}>{revealed}</div>}
                <div className="rowflex" style={{ marginTop: 8, flexWrap: 'wrap' }}>
                  <button className={`btn ${snapshot.api_key_required ? 'ghost' : 'amber'}`} style={{ fontSize: 11, padding: '4px 9px' }} disabled={busy} onClick={toggleKey}>
                    {snapshot.api_key_required ? t('set.keyDisable') : t('set.keyEnable')}
                  </button>
                  <button className="btn ghost" style={{ fontSize: 11, padding: '4px 9px' }} disabled={!snapshot.api_key_required || busy} onClick={rotate}>
                    {t('set.keyRotate')}
                  </button>
                  {snapshot.api_key_required && (
                    <button className="btn ghost" style={{ fontSize: 11, padding: '4px 9px' }} onClick={reveal}>
                      {revealed ? t('set.keyHide') : t('set.keyReveal')}
                    </button>
                  )}
                </div>
              </div>
            </div>

            <div className="advanced-section">
              <div className="ph">
                <h2>{t('set.accelTitle')}</h2>
                <span className="en">ACCEL</span>
              </div>
              {cfg ? (
                <>
                  <div className="formgrid accel-form">
                    <div className="field">
                      <label>{t('set.githubMirror')}</label>
                      <input
                        type="text"
                        value={cfg.github_mirror}
                        onChange={(e) => update('github_mirror', e.target.value)}
                        placeholder="ghspeed"
                      />
                      <span className="hint">{t('set.githubMirrorHint')}</span>
                      {accel && (
                        <div className="rowflex" style={{ marginTop: 5, flexWrap: 'wrap' }}>
                          <button
                            className={`btn ${cfg.github_mirror === 'ghspeed' ? 'amber' : 'ghost'}`}
                            style={{ fontSize: 11, padding: '4px 9px' }}
                            onClick={() => update('github_mirror', 'ghspeed')}
                          >
                            {t('set.githubAuto')}
                          </button>
                          <button
                            className={`btn ${cfg.github_mirror === 'direct' ? 'amber' : 'ghost'}`}
                            style={{ fontSize: 11, padding: '4px 9px' }}
                            onClick={() => update('github_mirror', 'direct')}
                          >
                            {t('set.githubDirect')}
                          </button>
                          {accel.github_mirror_presets.map((url) => (
                            <button
                              key={url}
                              className={`btn ${cfg.github_mirror === url ? 'amber' : 'ghost'}`}
                              style={{ fontSize: 11, padding: '4px 9px' }}
                              onClick={() => update('github_mirror', url)}
                            >
                              {url}
                            </button>
                          ))}
                        </div>
                      )}
                      {accel && (
                        <div className="small" style={{ marginTop: 5, color: 'var(--ink-3)', lineHeight: 1.55 }}>
                          <div>
                            {accel.ghspeed.installed
                              ? `${t('set.ghspeedDetected')}${accel.ghspeed.mirrors.length > 0 ? ` · ${t('set.ghspeedMirrors')}: ${accel.ghspeed.mirrors.join(' , ')}` : ` · ${t('set.ghspeedNoMirrors')}`}`
                              : t('set.ghspeedMissing')}
                            {accel.ghspeed.hosts_pinned ? ` · ${t('set.ghspeedHosts')}` : ''}
                          </div>
                          <div style={{ fontFamily: 'var(--mono)', wordBreak: 'break-all' }}>
                            {cfg.github_mirror === 'ghspeed' || cfg.github_mirror === 'auto'
                              ? `${t('set.ghspeedActive')}: ${accel.active_github_mirrors.length > 0 ? accel.active_github_mirrors.join(' , ') : t('set.githubDirect')}`
                              : ''}
                          </div>
                        </div>
                      )}
                    </div>
                    <div className="field">
                      <label>{t('set.hfEndpoint')}</label>
                      <input
                        type="text"
                        value={cfg.hf_endpoint}
                        onChange={(e) => update('hf_endpoint', e.target.value)}
                        placeholder={accel?.default_hf_endpoint ?? 'https://hf-mirror.com'}
                      />
                      <span className="hint">{t('set.hfEndpointHint')}</span>
                      {accel && (
                        <div className="rowflex" style={{ marginTop: 5, flexWrap: 'wrap' }}>
                          {accel.hf_endpoint_presets.map((url) => (
                            <button
                              key={url}
                              className={`btn ${cfg.hf_endpoint === url ? 'amber' : 'ghost'}`}
                              style={{ fontSize: 11, padding: '4px 9px' }}
                              onClick={() => update('hf_endpoint', url)}
                            >
                              {url}
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                    <div className="field">
                      <label>{t('set.tsMirror')}</label>
                      <input
                        type="text"
                        value={cfg.tailscale_mirror}
                        onChange={(e) => update('tailscale_mirror', e.target.value)}
                        placeholder="https://mirror.example.com/tailscale"
                      />
                      <span className="hint">{t('set.tsMirrorHint')}</span>
                    </div>
                    <div className="field">
                      <label>{t('set.tsInstaller')}</label>
                      <div className="rowflex" style={{ alignItems: 'stretch', flexWrap: 'nowrap' }}>
                        <input
                          type="text"
                          value={cfg.tailscale_installer}
                          onChange={(e) => update('tailscale_installer', e.target.value)}
                          placeholder={t('set.tsInstallerPlaceholder')}
                          style={{ flex: 1, minWidth: 0 }}
                        />
                        <button className="btn ghost" type="button" onClick={pickTsInstaller} style={{ flex: 'none', fontSize: 11, padding: '4px 10px' }}>
                          {t('set.browse')}
                        </button>
                        {cfg.tailscale_installer && (
                          <button className="btn ghost" type="button" onClick={() => update('tailscale_installer', '')} style={{ flex: 'none', fontSize: 11, padding: '4px 10px' }}>
                            {t('set.reset')}
                          </button>
                        )}
                      </div>
                      <span className="hint">{t('set.tsInstallerHint')}</span>
                    </div>
                  </div>
                  <div className="formactions">
                    <span className="small muted">{t('set.accelNote')}</span>
                    <button className="btn amber" disabled={saving} onClick={save}>{saving ? t('c.saving') : t('set.save')}</button>
                  </div>
                </>
              ) : (
                <div className="pb small muted" style={{ padding: 12 }}>
                  {t('set.demoNote')}
                </div>
              )}
            </div>

            <div className="advanced-section">
              <div className="ph">
                <h2>{t('set.diagTitle')}</h2>
                <span className="en">DIAG</span>
              </div>
              <div className="kv">
                <span className="k">Version</span>
                <span className="v">
                  FineStar {snapshot.version} · {snapshot.host_name} · {snapshot.platform}
                </span>
              </div>
              <div className="note" style={{ margin: '0 12px 8px', paddingTop: 6 }}>
                {t('set.bootNote')}
              </div>
            </div>

            <div className="advanced-section">
              <div className="ph">
                <h2>{t('upd.appTitle')}</h2>
                <span className="en">APP UPDATE</span>
                <div className="r">
                  {appUpdate?.available && <span className="pill warn">{appUpdate.latest_version}</span>}
                </div>
              </div>
              <div className="kv">
                <span className="k">{t('upd.current')}</span>
                <span className="v">FineStar {snapshot.version}</span>
              </div>
              <div className="kv">
                <span className="k">{t('upd.latestVer')}</span>
                <span className="v" style={{ color: appUpdate?.available ? '#E6BF6E' : appUpdate?.latest_version ? '#8FBF6A' : 'var(--ink-3)' }}>
                  {appUpdate?.latest_version ?? '—'}
                </span>
              </div>
              <div className="pb" style={{ padding: '6px 12px 10px' }}>
                <div className="rowflex" style={{ flexWrap: 'wrap' }}>
                  <button className="btn ghost" style={{ fontSize: 11, padding: '4px 9px' }} disabled={demo || checkingUpdate || installingUpdate} onClick={checkUpdate}>
                    {checkingUpdate ? t('upd.checking') : t('upd.check')}
                  </button>
                  {appUpdate?.available && (
                    <button className="btn amber" style={{ fontSize: 11, padding: '4px 9px' }} disabled={installingUpdate || checkingUpdate} onClick={installUpdate}>
                      {installingUpdate ? t('upd.staging') : t('upd.install')}
                    </button>
                  )}
                </div>
                {updateStatus ? (
                  <div className="small" style={{ marginTop: 6, color: updateStatus.startsWith(t('upd.failed')) ? '#E08A78' : 'var(--ink-2)' }}>{updateStatus}</div>
                ) : appUpdate?.error ? (
                  <div className="small" style={{ marginTop: 6, color: '#E08A78' }}>{appUpdate.error}</div>
                ) : appUpdate && !appUpdate.available ? (
                  <div className="small" style={{ marginTop: 6, color: '#8FBF6A' }}>{t('upd.upToDate')}</div>
                ) : null}
                {appUpdate?.available && <div className="small muted" style={{ marginTop: 6 }}>{t('upd.installNote')}</div>}
              </div>
            </div>

            <div className="formactions">
              <button className="btn amber" disabled={saving || !cfg} onClick={save}>
                {saving ? t('c.saving') : t('set.save')}
              </button>
              <span className="small muted">{cfg?.language === 'en' ? 'English' : '中文'} · config.json</span>
            </div>
          </div>
        </details>

      </div>
      </div>
    </section>
  );
}
