import { useEffect, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchConfig, fetchStrata, fetchUpdates, installStrata as installStrataApi, saveConfig, type StrataProbe, type UpdatesInfo } from '../api';
import type { Lang, Page, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  demo: boolean;
  onToast: (msg: string) => void;
  onSnapshot: (s: ServiceSnapshot) => void;
  onGo: (page: Page) => void;
}

export default function Models({ snapshot, lang, demo, onToast, onSnapshot, onGo }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [name, setName] = useState(snapshot.model_name);
  const [path, setPath] = useState(snapshot.model_path ?? '');
  const [saving, setSaving] = useState(false);
  const [strata, setStrata] = useState<StrataProbe | null>(null);
  const [installing, setInstalling] = useState(false);
  const [updates, setUpdates] = useState<UpdatesInfo | null>(null);

  useEffect(() => {
    setName(snapshot.model_name);
    setPath(snapshot.model_path ?? '');
  }, [snapshot.model_name, snapshot.model_path]);

  useEffect(() => {
    if (demo) return;
    fetchStrata().then(setStrata);
    fetchUpdates().then(setUpdates);
  }, [demo]);

  const install = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setInstalling(true);
    const res = await installStrataApi();
    setInstalling(false);
    if (res.data) setStrata(res.data);
    else fetchStrata().then(setStrata);
    fetchUpdates().then(setUpdates);
    if (res.ok) onToast(res.message ?? t('mod.installDone'));
    else onToast(`${t('mod.installFail')}${res.error ? `：${res.error}` : ''}`);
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
    const res = await saveConfig({ ...cfg, model_name: name.trim(), model_path: path.trim() });
    setSaving(false);
    if (res.ok) {
      if (res.data) onSnapshot(res.data);
      onToast(t('mod.saved'));
      onGo('overview');
    } else {
      onToast(t('toast.saveFailed', { error: res.error ?? 'unknown' }));
    }
  };

  return (
    <section className="screen" id="screen-models">
      <div className="pagehead">
        <h1>{t('mod.title')}</h1>
        <span className="tag">MODELS · 01</span>
        <span className="sub">{t('mod.sub')}</span>
      </div>
      <div className="grid">
        <div className="panel" style={{ gridColumn: 'span 7' }}>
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

        <div className="panel" style={{ gridColumn: 'span 5' }}>
          <div className="ph">
            <h2>{t('mod.strataTitle')}</h2>
            <span className="en">RUNTIME</span>
          </div>
          <div>
            <div className="kv">
              <span className="k">{t('mod.strataProbe')}</span>
              <span className="v" style={{ color: strata?.available ? '#8FBF6A' : strata ? '#E08A78' : 'var(--ink-3)' }}>
                {strata ? (strata.available ? t('mod.strataOk') : t('mod.strataMissing')) : demo ? '—' : '…'}
              </span>
            </div>
            <div className="kv">
              <span className="k">{t('mod.version')}</span>
              <span className="v">{strata?.version ?? strata?.detail ?? '—'}</span>
            </div>
            {updates?.strata.update_available && strata?.available && (
              <div className="kv">
                <span className="k">{t('upd.title')}</span>
                <span className="v" style={{ color: '#E6BF6E', fontFamily: 'inherit' }}>
                  {t('upd.available', { latest: updates.strata.latest ?? '' })}
                </span>
                <button className="btn amber" disabled={installing} onClick={install} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
                  {installing ? t('upd.updating') : t('upd.update')}
                </button>
              </div>
            )}
          </div>
          {strata && !strata.available && (
            <div className="pb" style={{ paddingBottom: 4 }}>
              <button className="btn amber" disabled={installing} onClick={install} style={{ fontSize: 11, padding: '5px 10px' }}>
                {installing ? t('mod.installingStrata') : t('mod.installStrata')}
              </button>
              <div className="note" style={{ marginTop: 8 }}>{t('mod.installHint')}</div>
            </div>
          )}
          <div className="pb">
            <div className="note" style={{ marginTop: 0, paddingTop: 0, borderTop: 0 }}>
              {t('mod.setHint')}
            </div>
          </div>
        </div>

        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('mod.catalogTitle')}</h2>
            <span className="en">CATALOG</span>
          </div>
          <div className="pb">
            <div className="note" style={{ marginTop: 0, paddingTop: 0, borderTop: 0 }}>
              {t('mod.catalogNote')}
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
