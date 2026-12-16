import { useEffect, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import {
  fetchConfig,
  fetchStrata,
  fetchTailscale,
  fetchUpdates,
  installStrata as installStrataApi,
  installTailscale,
  postAction,
  rotateApiKey,
  saveConfig,
  setAutostart,
  showApiKey,
  type AppConfig,
  type StrataProbe,
  type TailscaleStatus,
  type UpdatesInfo,
} from '../api';
import CopyButton from '../CopyButton';
import Select from '../Select';
import type { Lang, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  demo: boolean;
  onLang: (lang: Lang) => void;
  onToast: (msg: string) => void;
  onCopy: (value: string) => void;
  onSnapshot: (s: ServiceSnapshot) => void;
}

const ARGS_HINT = 'serve --host 127.0.0.1 --port {port} --model {model}';

export default function Settings({ snapshot, lang, demo, onLang, onToast, onCopy, onSnapshot }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [cfg, setCfg] = useState<AppConfig | null>(null);
  const [argsText, setArgsText] = useState('');
  const [saving, setSaving] = useState(false);
  const [strata, setStrata] = useState<StrataProbe | null>(null);
  const [ts, setTs] = useState<TailscaleStatus | null>(null);
  const [revealed, setRevealed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [installingTs, setInstallingTs] = useState(false);
  const [installingStrata, setInstallingStrata] = useState(false);
  const [updates, setUpdates] = useState<UpdatesInfo | null>(null);

  useEffect(() => {
    if (demo) return;
    fetchConfig().then((c) => {
      if (c) {
        setCfg(c);
        setArgsText(c.strata_args.join(' '));
      }
    });
    fetchStrata().then(setStrata);
    fetchTailscale().then(setTs);
    fetchUpdates().then(setUpdates);
  }, [demo]);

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
      startup_timeout_secs: Number(cfg.startup_timeout_secs) || 15,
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

  const installTs = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setInstallingTs(true);
    const res = await installTailscale();
    setInstallingTs(false);
    if (res.data) setTs(res.data);
    else fetchTailscale().then(setTs);
    fetchUpdates().then(setUpdates);
    if (res.ok) onToast(res.message ?? t('rem.installDone'));
    else onToast(`${t('rem.installFail')}${res.error ? `：${res.error}` : ''}`);
  };

  const installStrata = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setInstallingStrata(true);
    const res = await installStrataApi();
    setInstallingStrata(false);
    if (res.data) setStrata(res.data);
    else fetchStrata().then(setStrata);
    fetchUpdates().then(setUpdates);
    if (res.ok) onToast(res.message ?? t('mod.installDone'));
    else onToast(`${t('mod.installFail')}${res.error ? `：${res.error}` : ''}`);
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
      {demo && <div className="banner warn">{t('set.demoNote')}</div>}
      <div className="grid">
        <div className="panel" style={{ gridColumn: 'span 7' }}>
          <div className="ph">
            <h2>{t('set.model')}</h2>
            <span className="en">MODEL</span>
          </div>
          {cfg ? (
            <>
              <div className="formgrid">
                <div className="field">
                  <label>{t('set.modelName')}</label>
                  <input type="text" value={cfg.model_name} onChange={(e) => update('model_name', e.target.value)} placeholder="qwen3.8-flash-next" />
                </div>
                <div className="field">
                  <label>{t('set.upstream')}</label>
                  <input type="text" value={cfg.upstream_url} onChange={(e) => update('upstream_url', e.target.value)} placeholder="http://127.0.0.1:8080" />
                </div>
                <div className="field wide">
                  <label>{t('set.modelPath')}</label>
                  <input type="text" value={cfg.model_path} onChange={(e) => update('model_path', e.target.value)} placeholder="/models/qwen3.8-flash-next.gguf" />
                  <span className="hint">{t('set.modelPathHint')}</span>
                </div>
                <div className="field">
                  <label>{t('set.strataBin')}</label>
                  <input type="text" value={cfg.strata_bin} onChange={(e) => update('strata_bin', e.target.value)} placeholder="strata" />
                </div>
                <div className="field">
                  <label>{t('set.localPort')}</label>
                  <input type="number" value={cfg.local_port} onChange={(e) => update('local_port', Number(e.target.value))} />
                </div>
                <div className="field wide">
                  <label>{t('set.strataArgs')}</label>
                  <textarea value={argsText} onChange={(e) => setArgsText(e.target.value)} placeholder={ARGS_HINT} rows={2} />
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
                  <label>{t('set.tailscaleBin')}</label>
                  <input type="text" value={cfg.tailscale_bin} onChange={(e) => update('tailscale_bin', e.target.value)} placeholder="tailscale" />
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
              </div>
              <div className="formactions">
                <button className="btn amber" disabled={saving} onClick={save}>
                  {saving ? t('c.saving') : t('set.save')}
                </button>
                <span className="small muted">{cfg.language === 'en' ? 'English' : '中文'} · config.json</span>
              </div>
            </>
          ) : (
            <div className="pb small muted" style={{ padding: 12 }}>
              {t('set.demoNote')}
            </div>
          )}
        </div>

        <div className="panel" style={{ gridColumn: 'span 5' }}>
          <div className="ph">
            <h2>{t('set.keyTitle')}</h2>
            <span className="en">AUTH</span>
            <div className="r">
              <span className={`pill ${snapshot.api_key_required ? 'on' : 'off'}`}>{snapshot.api_key_required ? t('set.keyOn') : t('set.keyOff')}</span>
            </div>
          </div>
          <div className="pb" style={{ padding: '10px 12px' }}>
            <div className="small muted">{t('set.keyNote')}</div>
            <div className="small" style={{ marginTop: 6, fontFamily: 'var(--mono)', color: 'var(--ink-2)' }}>
              {snapshot.api_key_preview ?? t('set.keyEmpty')}
            </div>
            {revealed && <div className="codeblock" style={{ margin: '8px 0 0' }}>{revealed}</div>}
            <div className="rowflex" style={{ marginTop: 10, flexWrap: 'wrap' }}>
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
          <div className="ph" style={{ borderTop: '1px solid #0E0F10' }}>
            <h2>{t('set.diagTitle')}</h2>
            <span className="en">DIAG</span>
          </div>
          <div>
            <div className="kv" style={{ flexWrap: 'wrap' }}>
              <span className="k">{t('set.strataProbe')}</span>
              <span className="v" style={{ minWidth: 200, color: strata?.available ? (updates?.strata.update_available ? '#E6BF6E' : '#8FBF6A') : strata ? '#E08A78' : 'var(--ink-3)' }}>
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
              {strata?.available && updates?.strata.update_available && (
                <button className="btn amber" disabled={installingStrata} onClick={installStrata} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installingStrata ? t('upd.updating') : t('upd.update')}
                </button>
              )}
            </div>
            <div className="kv" style={{ flexWrap: 'wrap' }}>
              <span className="k">{t('set.tailscaleState')}</span>
              <span className="v" style={{ minWidth: 200, color: ts?.installed ? (updates?.tailscale.update_available ? '#E6BF6E' : ts.running ? '#8FBF6A' : '#E6BF6E') : ts ? '#E08A78' : 'var(--ink-3)' }}>
                {ts
                  ? `${ts.installed ? (ts.running ? 'Running' : 'Stopped') : t('rem.tsNotInstalled')}${ts.version ? ` · ${ts.version}` : ''}${ts.dns_name ? ` · ${ts.dns_name}` : ''}${ts.detail ? ` · ${ts.detail}` : ''}${updates?.tailscale.update_available ? ` · ${t('upd.available', { latest: updates.tailscale.latest ?? '' })}` : ''}`
                  : '—'}
              </span>
              {ts && !ts.installed && (
                <button className="btn amber" disabled={installingTs} onClick={installTs} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installingTs ? t('rem.installing') : t('rem.installBtn')}
                </button>
              )}
              {ts?.installed && updates?.tailscale.update_available && (
                <button className="btn amber" disabled={installingTs} onClick={installTs} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installingTs ? t('upd.updating') : t('upd.update')}
                </button>
              )}
            </div>
            <div className="kv">
              <span className="k">Version</span>
              <span className="v">
                FineStar {snapshot.version} · {snapshot.host_name} · {snapshot.platform}
              </span>
            </div>
          </div>
        </div>

        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('set.bootTitle')}</h2>
            <span className="en">STARTUP</span>
          </div>
          <div>
            <div className="kv">
              <span className="k">{t('set.bootApp')}</span>
              <span className="v" style={{ fontFamily: 'inherit', color: 'var(--ink-2)' }}>
                {t('set.bootAppHint')}
              </span>
              <button className={`sw${snapshot.autostart_app ? ' on' : ''}`} disabled={busy} onClick={toggleBootApp} aria-label={t('set.bootApp')}>
                <i />
              </button>
            </div>
            <div className="kv">
              <span className="k">{t('set.bootService')}</span>
              <span className="v" style={{ fontFamily: 'inherit', color: 'var(--ink-2)' }}>
                {t('set.bootServiceHint')}
              </span>
              <button className={`sw${snapshot.autostart_service ? ' on' : ''}`} disabled={busy} onClick={toggleBootService} aria-label={t('set.bootService')}>
                <i />
              </button>
            </div>
          </div>
          <div className="note" style={{ margin: '0 12px 10px', paddingTop: 8 }}>
            {t('set.bootNote')}
          </div>
        </div>
      </div>
    </section>
  );
}
