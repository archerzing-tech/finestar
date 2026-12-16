import { useEffect, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchConnect, postAction, rotateApiKey, showApiKey, type ConnectInfo } from '../api';
import type { Lang, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  demo: boolean;
  onCopy: (value: string) => void;
  onToast: (msg: string) => void;
  onSnapshot: (s: ServiceSnapshot) => void;
}

export default function Connect({ snapshot, lang, demo, onCopy, onToast, onSnapshot }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [info, setInfo] = useState<ConnectInfo | null>(null);
  const [revealed, setRevealed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const load = async () => {
    const data = await fetchConnect();
    setInfo(data);
  };

  useEffect(() => {
    if (demo) {
      setInfo(localInfo(snapshot));
      return;
    }
    load();
  }, [demo, snapshot.api_key_required, snapshot.local_base_url, snapshot.remote_base_url, snapshot.model_name]);

  const shown: ConnectInfo = info ?? localInfo(snapshot);

  const toggleKey = async () => {
    if (demo) {
      onToast(t('conn.demoNote'));
      return;
    }
    setBusy(true);
    const res = await postAction('/api/apikey', { action: snapshot.api_key_required ? 'disable' : 'enable' });
    setBusy(false);
    setRevealed(null);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(res.error);
    await load();
  };

  const rotate = async () => {
    if (demo) {
      onToast(t('conn.demoNote'));
      return;
    }
    const res = await rotateApiKey();
    if (res.ok && res.key) {
      setRevealed(res.key);
      onToast(t('conn.keyRotated'));
      const snap = await postAction('/api/apikey', { action: 'status' });
      if (snap.data) onSnapshot(snap.data);
      await load();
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

  return (
    <section className="screen" id="screen-connect">
      <div className="pagehead">
        <h1>{t('conn.title')}</h1>
        <span className="tag">CONNECT · 01</span>
        <span className="sub">{t('conn.sub')}</span>
      </div>
      {demo && <div className="banner warn">{t('conn.demoNote')}</div>}
      <div className="grid">
        <div className="panel" style={{ gridColumn: 'span 7' }}>
          <div className="ph">
            <h2>{t('conn.openai')}</h2>
            <span className="en">ENDPOINT</span>
          </div>
          <div style={{ paddingTop: 4 }}>
            <div className="kv">
              <span className="k">{t('conn.openai')}</span>
              <span className="v">{shown.base_url}</span>
              <button className="btn ghost" style={{ fontSize: 11, padding: '3px 8px' }} onClick={() => onCopy(shown.base_url)}>
                {t('c.copy')}
              </button>
            </div>
            <div className="kv">
              <span className="k">{t('conn.anthropic')}</span>
              <span className="v">{shown.root_url}</span>
              <button className="btn ghost" style={{ fontSize: 11, padding: '3px 8px' }} onClick={() => onCopy(shown.root_url)}>
                {t('c.copy')}
              </button>
            </div>
            <div className="kv">
              <span className="k">{t('conn.remote')}</span>
              <span className="v" style={shown.remote_base_url ? { color: '#9FE6DD' } : { color: 'var(--ink-3)' }}>
                {shown.remote_base_url ?? t('conn.remoteOff')}
              </span>
              {shown.remote_base_url && (
                <button className="btn ghost" style={{ fontSize: 11, padding: '3px 8px' }} onClick={() => onCopy(shown.remote_base_url ?? '')}>
                  {t('c.copy')}
                </button>
              )}
            </div>
            <div className="kv">
              <span className="k">{t('svc.model')}</span>
              <span className="v">{shown.model || '—'}</span>
            </div>
          </div>
        </div>

        <div className="panel" style={{ gridColumn: 'span 5' }}>
          <div className="ph">
            <h2>{t('conn.key')}</h2>
            <span className="en">AUTH</span>
            <div className="r">
              <span className={`pill ${snapshot.api_key_required ? 'on' : 'off'}`}>{snapshot.api_key_required ? t('set.keyOn') : t('set.keyOff')}</span>
            </div>
          </div>
          <div className="pb">
            <div style={{ fontSize: 12, color: 'var(--ink-2)', lineHeight: 1.6 }}>
              {snapshot.api_key_required ? t('conn.keyOn') : t('conn.keyOff')}
            </div>
            <div className="small muted" style={{ marginTop: 6, fontFamily: 'var(--mono)' }}>
              {snapshot.api_key_preview ? t('conn.keyPreview', { preview: snapshot.api_key_preview }) : t('set.keyEmpty')}
            </div>
            {revealed && (
              <div className="codeblock" style={{ margin: '8px 0 0' }}>
                {revealed}
              </div>
            )}
            <div style={{ display: 'flex', gap: 8, marginTop: 12, flexWrap: 'wrap' }}>
              <button className={`btn ${snapshot.api_key_required ? 'ghost' : 'amber'}`} disabled={busy} onClick={toggleKey}>
                {snapshot.api_key_required ? t('conn.keyDisable') : t('conn.keyEnable')}
              </button>
              <button className="btn ghost" disabled={!snapshot.api_key_required || busy} onClick={rotate} title={!snapshot.api_key_required ? t('conn.keyOn') : undefined}>
                {t('conn.keyRotate')}
              </button>
              {snapshot.api_key_required && (
                <button className="btn ghost" onClick={reveal}>
                  {revealed ? t('conn.keyHide') : t('conn.keyReveal')}
                </button>
              )}
            </div>
          </div>
        </div>

        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('conn.env')}</h2>
            <span className="en">SHELL</span>
          </div>
          <div className="codeblock" style={{ marginTop: 10 }}>
            {shown.env}
            <button className="btn ghost cp" style={{ fontSize: 11, padding: '2px 7px' }} onClick={() => onCopy(shown.env)}>
              {t('c.copy')}
            </button>
          </div>
          <div className="ph" style={{ borderTop: '1px solid #0E0F10' }}>
            <h2>{t('conn.curl')}</h2>
            <span className="en">CURL</span>
          </div>
          <div className="codeblock" style={{ marginTop: 10 }}>
            {shown.curl}
            <button className="btn ghost cp" style={{ fontSize: 11, padding: '2px 7px' }} onClick={() => onCopy(shown.curl)}>
              {t('c.copy')}
            </button>
          </div>
        </div>
      </div>
    </section>
  );
}

function localInfo(snapshot: ServiceSnapshot): ConnectInfo {
  const root = snapshot.local_base_url.replace(/\/v1$/, '');
  const remoteRoot = snapshot.remote_base_url ? snapshot.remote_base_url.replace(/\/v1$/, '') : null;
  const key = snapshot.api_key_required ? '<your-api-key>' : 'not-needed';
  const model = snapshot.model_name || 'your-model';
  return {
    base_url: snapshot.local_base_url,
    root_url: root,
    remote_base_url: snapshot.remote_base_url,
    remote_root_url: remoteRoot,
    api_key_required: snapshot.api_key_required,
    model: snapshot.model_name,
    env: `export OPENAI_BASE_URL=${snapshot.local_base_url} OPENAI_API_KEY=${key}\nexport ANTHROPIC_BASE_URL=${root} ANTHROPIC_AUTH_TOKEN=${key}`,
    curl: `curl ${snapshot.local_base_url}/chat/completions \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer ${key}' \\\n  -d '{"model":"${model}","stream":true,"messages":[{"role":"user","content":"hi"}]}'`,
  };
}
