import { useEffect, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchConnect, fixLanFirewall, postAction, rotateApiKey, showApiKey, type ConnectInfo } from '../api';
import CopyButton from '../CopyButton';
import type { Domain, Lang, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  domain: Domain;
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
  const [fixing, setFixing] = useState(false);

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
  }, [demo, snapshot.api_key_required, snapshot.local_base_url, snapshot.lan_base_url, snapshot.lan_base_url_v6, snapshot.remote_base_url, snapshot.model_name]);

  const shown: ConnectInfo = info ?? localInfo(snapshot);
  const running = snapshot.state === 'available';
  const fw = snapshot.lan_firewall;
  const fwBlocked = !!(
    shown.lan_base_url &&
    fw &&
    fw.firewall &&
    (fw.blocked || !fw.allowed)
  );

  const fixFirewall = async () => {
    if (demo) {
      onToast(t('conn.demoNote'));
      return;
    }
    setFixing(true);
    const res = await fixLanFirewall();
    setFixing(false);
    if (res.data) onSnapshot(res.data);
    if (res.ok) {
      onToast(t('conn.fwFixed'));
    } else if (res.error) {
      onToast(res.error);
    }
    await load();
  };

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
      <div className="pagescroll">
      {demo && <div className="banner warn">{t('conn.demoNote')}</div>}
      <div className="grid">
        {fwBlocked && fw && (
          <div className="panel" style={{ gridColumn: 'span 12' }}>
            <div className="ph">
              <h2>{t('conn.fwTitle')}</h2>
              <span className="en">FIREWALL</span>
            </div>
            <div className="pb" style={{ paddingTop: 8 }}>
              <div className="banner warn" style={{ margin: '0 0 8px' }}>
                {t('conn.fwBody', { profile: fw.profile ?? '—' })}
              </div>
              <div style={{ display: 'flex', alignItems: 'center', gap: 10, flexWrap: 'wrap', margin: '0 0 10px' }}>
                <button className="btn amber" disabled={fixing} onClick={fixFirewall} style={{ minWidth: 128 }}>
                  {fixing ? t('conn.fwFixing') : t('conn.fwFixBtn')}
                </button>
                <span className="small muted" style={{ flex: 1, minWidth: 220 }}>
                  {t('conn.fwFixHint')}
                </span>
              </div>
              <div className="small muted">{t('conn.fwCmd')}</div>
              {fw.command && (
                <div className="codeblock" style={{ margin: '6px 0 8px' }}>
                  {fw.command}
                  <CopyButton lang={lang} className="btn ghost cpbtn cp" onClick={() => onCopy(fw.command ?? '')} />
                </div>
              )}
              <div className="note" style={{ margin: 0, paddingTop: 0, borderTop: 0 }}>
                {t('conn.fwNote')}
              </div>
            </div>
          </div>
        )}
        <div className="panel" style={{ gridColumn: 'span 7' }}>
          <div className="ph">
            <h2>{t('conn.openai')}</h2>
            <span className="en">ENDPOINT</span>
          </div>
          <div style={{ paddingTop: 4 }}>
            <div className="kv">
              <span className="k">{t('conn.openai')}</span>
              <span className={`v${running ? ' live' : ''}`}>{shown.base_url}</span>
              <CopyButton lang={lang} onClick={() => onCopy(shown.base_url)} />
            </div>
            <div className="kv">
              <span className="k">{t('conn.anthropic')}</span>
              <span className={`v${running ? ' live' : ''}`}>{shown.root_url}</span>
              <CopyButton lang={lang} onClick={() => onCopy(shown.root_url)} />
            </div>
            <div className="kv">
              <span className="k">{t('conn.lan')}</span>
              <span
                className={`v${running && shown.lan_base_url ? ' live' : ''}`}
                style={shown.lan_base_url ? undefined : { color: 'var(--ink-3)' }}
              >
                {shown.lan_base_url ?? t('conn.lanOff')}
              </span>
              {shown.lan_base_url && (
                <CopyButton lang={lang} onClick={() => onCopy(shown.lan_base_url ?? '')} />
              )}
            </div>
            {shown.lan_base_url_v6 && shown.lan_base_url_v6 !== shown.lan_base_url && (
              <div className="kv">
                <span className="k">{t('conn.lanV6')}</span>
                <span className={`v${running ? ' live' : ''}`}>{shown.lan_base_url_v6}</span>
                <CopyButton lang={lang} onClick={() => onCopy(shown.lan_base_url_v6 ?? '')} />
              </div>
            )}
            <div className="kv">
              <span className="k">{t('conn.remote')}</span>
              <span
                className={`v${running && shown.remote_base_url ? ' live' : ''}`}
                style={
                  shown.remote_base_url
                    ? running ? undefined : { color: '#9FE6DD' }
                    : { color: 'var(--ink-3)' }
                }
              >
                {shown.remote_base_url ?? t('conn.remoteOff')}
              </span>
              {shown.remote_base_url && (
                <CopyButton lang={lang} onClick={() => onCopy(shown.remote_base_url ?? '')} />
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
            <CopyButton lang={lang} className="btn ghost cpbtn cp" onClick={() => onCopy(shown.env)} />
          </div>
          <div className="ph" style={{ borderTop: '1px solid #0E0F10' }}>
            <h2>{t('conn.curl')}</h2>
            <span className="en">CURL</span>
          </div>
          <div className="codeblock" style={{ marginTop: 10 }}>
            {shown.curl}
            <CopyButton lang={lang} className="btn ghost cpbtn cp" onClick={() => onCopy(shown.curl)} />
          </div>
        </div>
      </div>
      </div>
    </section>
  );
}

function localInfo(snapshot: ServiceSnapshot): ConnectInfo {
  const root = snapshot.local_base_url.replace(/\/v1$/, '');
  const lanRoot = snapshot.lan_base_url ? snapshot.lan_base_url.replace(/\/v1$/, '') : null;
  const lanV6Root = snapshot.lan_base_url_v6 ? snapshot.lan_base_url_v6.replace(/\/v1$/, '') : null;
  const remoteRoot = snapshot.remote_base_url ? snapshot.remote_base_url.replace(/\/v1$/, '') : null;
  const key = snapshot.api_key_required ? '<your-api-key>' : 'not-needed';
  const model = snapshot.model_name || 'your-model';
  return {
    base_url: snapshot.local_base_url,
    root_url: root,
    lan_base_url: snapshot.lan_base_url,
    lan_root_url: lanRoot,
    lan_base_url_v6: snapshot.lan_base_url_v6,
    lan_root_url_v6: lanV6Root,
    remote_base_url: snapshot.remote_base_url,
    remote_root_url: remoteRoot,
    api_key_required: snapshot.api_key_required,
    model: snapshot.model_name,
    env: `export OPENAI_BASE_URL=${snapshot.local_base_url} OPENAI_API_KEY=${key}\nexport ANTHROPIC_BASE_URL=${root} ANTHROPIC_AUTH_TOKEN=${key}`,
    curl: `curl ${snapshot.local_base_url}/chat/completions \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer ${key}' \\\n  -d '{"model":"${model}","stream":true,"messages":[{"role":"user","content":"hi"}]}'`,
  };
}
