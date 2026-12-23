import { useEffect, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchConnect, fetchRemoteHosts, fixLanFirewall, postAction, rotateApiKey, setActiveRemote, showApiKey, testRemoteHost, verifyConnection, type ConnectInfo, type RemoteHost, type VerifyResult } from '../api';
import ConfirmDialog from '../ConfirmDialog';
import CopyButton from '../CopyButton';
import Select from '../Select';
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

function CopyIcon({ onClick, title }: { onClick: () => void; title: string }) {
  return (
    <button className="copyic" onClick={onClick} title={title} aria-label={title}>
      <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
        <rect x="5.2" y="5.2" width="8.2" height="8.2" />
        <path d="M10.8 5.2V2.6H2.6v8.2h2.6" />
      </svg>
    </button>
  );
}

export default function Connect({ snapshot, lang, domain, demo, onCopy, onToast, onSnapshot }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [info, setInfo] = useState<ConnectInfo | null>(null);
  const [revealed, setRevealed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [fixing, setFixing] = useState(false);
  const [keyDialog, setKeyDialog] = useState<'enable' | 'disable' | 'rotate' | null>(null);
  const [verifying, setVerifying] = useState(false);
  const [verifyResult, setVerifyResult] = useState<VerifyResult | null>(null);
  const [hosts, setHosts] = useState<RemoteHost[]>([]);
  const [target, setTarget] = useState('local');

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

  useEffect(() => {
    if (demo) {
      setHosts([{ id: 'demo-1', name: lang === 'zh' ? '家里的工作站' : 'Home workstation', root_url: 'https://home-pc.tailxxxx.ts.net:8443', has_key: false, active: false }]);
      return;
    }
    fetchRemoteHosts().then((list) => {
      setHosts(list);
      const active = list.find((h) => h.active);
      if (active) setTarget(active.id);
    });
  }, [demo]);

  const activeHost = hosts.find((h) => h.id === target) ?? null;
  const baseInfo = info ?? localInfo(snapshot);
  const hostRoot = activeHost ? activeHost.root_url.replace(/\/+$/, '') : '';
  const hostKey = activeHost?.has_key ? '<your-api-key>' : 'not-needed';
  const shown: ConnectInfo = activeHost
    ? {
        ...baseInfo,
        base_url: `${hostRoot}/v1`,
        root_url: hostRoot,
        lan_base_url: null,
        lan_root_url: null,
        lan_base_url_v6: null,
        lan_root_url_v6: null,
        remote_base_url: `${hostRoot}/v1`,
        remote_root_url: hostRoot,
        api_key_required: !!activeHost.has_key,
        model: activeHost.name,
        env: `export OPENAI_BASE_URL=${hostRoot}/v1 OPENAI_API_KEY=${hostKey}\nexport ANTHROPIC_BASE_URL=${hostRoot} ANTHROPIC_AUTH_TOKEN=${hostKey}`,
        curl: `curl ${hostRoot}/v1/chat/completions \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer ${hostKey}' \\\n  -d '{"model":"${baseInfo.model || 'your-model'}","stream":true,"messages":[{"role":"user","content":"hi"}]}'`,
      }
    : baseInfo;

  const changeTarget = async (v: string) => {
    setTarget(v);
    setVerifyResult(null);
    if (demo) return;
    const res = await setActiveRemote(v === 'local' ? '' : v);
    if (res.hosts) setHosts(res.hosts);
  };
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

  const toggleKeyNow = async () => {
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

  const toggleKey = () => {
    setKeyDialog(snapshot.api_key_required ? 'disable' : 'enable');
  };

  const rotateNow = async () => {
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

  const rotate = () => {
    setKeyDialog('rotate');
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

  const runVerify = async () => {
    if (verifying) return;
    setVerifyResult(null);
    if (demo) {
      setVerifyResult({ models: { ok: true, status: 200, error: null }, gen: { ok: true, status: 200, error: null, ttft_ms: 680 } });
      onToast(t('conn.verifyDemo'));
      return;
    }
    setVerifying(true);
    if (activeHost) {
      const res = await testRemoteHost(activeHost.id);
      const r = res.result;
      if (!res.ok || !r) {
        setVerifyResult({ models: { ok: false, status: null, error: res.error ?? 'offline' }, gen: { ok: false, status: null, error: 'skipped', ttft_ms: null } });
      } else {
        const models = r.models ?? { ok: r.ok, status: r.status, error: r.detail };
        const gen = r.gen ?? { ok: r.ok, status: r.status, error: r.ok ? null : r.detail, ttft_ms: null };
        setVerifyResult({ models, gen });
      }
      setVerifying(false);
      return;
    }
    const key = snapshot.api_key_required ? await showApiKey() : null;
    const res = await verifyConnection(shown.base_url, key, shown.model || snapshot.model_name);
    setVerifyResult(res);
    setVerifying(false);
  };

  const root = shown.root_url;
  const lanRoot = shown.lan_root_url;
  const key = shown.api_key_required ? '<your-api-key>' : 'not-needed';
  const viewCurl = `curl -X POST ${root}/v1/media/jobs \\\n  -H 'Content-Type: application/json' \\\n  -H 'Authorization: Bearer ${key}' \\\n  -d '{"recipe":{"schema":1,"kind":"video",\n       "prompt":"a cat walking","model_id":"<model-file>",\n       "refs":[],"loras":[],"knots":[],"output":{},"quant":{}}}'`;

  const rows: { dom?: Domain; pill: string; purpose: string; url: string; copy?: string; muted?: boolean }[] = [
    { dom: 'lang', pill: 'lang', purpose: t('conn2.openaiBase'), url: shown.base_url, copy: shown.base_url },
    { dom: 'lang', pill: 'lang', purpose: t('conn2.anthropicBase'), url: root, copy: root },
    { dom: 'lang', pill: 'lang', purpose: t('conn2.lanBase'), url: shown.lan_base_url ?? t('conn.lanOff'), copy: shown.lan_base_url ?? undefined, muted: !shown.lan_base_url },
    { dom: 'view', pill: 'view', purpose: t('conn2.mediaLocal'), url: root, copy: root },
    { dom: 'view', pill: 'view', purpose: t('conn2.mediaLan'), url: lanRoot ?? t('conn.lanOff'), copy: lanRoot ?? undefined, muted: !lanRoot },
    { dom: 'view', pill: 'view', purpose: t('conn2.mediaEndpoints'), url: t('conn2.mediaEndpointList') },
    { pill: 'off', purpose: t('conn.remote'), url: shown.remote_base_url ?? t('conn2.remoteOff'), copy: shown.remote_base_url ?? undefined, muted: !shown.remote_base_url },
  ];

  return (
    <section className="screen" id="screen-connect">
      <div className="pagehead">
        <h1>{t('conn.title')}</h1>
        <span className="tag">CONNECT · 01</span>
        <span className="sub">{t('conn2.endpoints')} · {t(domain === 'view' ? 'domain.view' : 'domain.lang')}</span>
        <div className="right">
          <span className={`pill ${snapshot.api_key_required ? 'warn' : 'off'}`}>{snapshot.api_key_required ? t('top.keyRequired') : t('top.nokey')}</span>
        </div>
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
                  <span className="small muted" style={{ flex: 1, minWidth: 220 }}>{t('conn.fwFixHint')}</span>
                </div>
                <div className="small muted">{t('conn.fwCmd')}</div>
                {fw.command && (
                  <div className="codeblock" style={{ margin: '6px 0 8px' }}>
                    {fw.command}
                    <CopyButton lang={lang} className="btn ghost cpbtn cp" onClick={() => onCopy(fw.command ?? '')} />
                  </div>
                )}
                <div className="note" style={{ margin: 0, paddingTop: 0, borderTop: 0 }}>{t('conn.fwNote')}</div>
              </div>
            </div>
          )}

          <div className="panel" style={{ gridColumn: 'span 12' }}>
            <div className="ph">
              <h2>{t('conn.target')}</h2>
              <span className="en">TARGET</span>
              <div className="r" style={{ minWidth: 220 }}>
                <Select
                  value={target}
                  ariaLabel={t('conn.target')}
                  options={[
                    { value: 'local', label: t('conn.targetLocal') },
                    ...hosts.map((h) => ({ value: h.id, label: h.name })),
                  ]}
                  onChange={changeTarget}
                />
              </div>
            </div>
          </div>

          <div className="panel" style={{ gridColumn: 'span 12' }}>
            <div className="ph">
              <h2>{t('conn2.endpoints')}</h2>
              <span className="en">ENDPOINTS</span>
              <div className="r chain-note">{t('conn2.sharedPort')}</div>
            </div>
            <div className="tablewrap">
              <table className="table ep-table">
                <thead>
                  <tr>
                    <th style={{ width: 84 }}>{t('conn2.domain')}</th>
                    <th style={{ width: 218 }}>{t('conn2.purpose')}</th>
                    <th>URL</th>
                    <th style={{ width: 70 }} className="copycell">{t('conn2.copy')}</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((r, i) => (
                    <tr key={`${r.pill}-${r.purpose}-${i}`} className={`ep-row${r.dom && r.dom !== domain ? ' dim' : ''}`}>
                      <td><span className={`pill ${r.pill}`}>{r.pill === 'off' ? t('conn2.remote') : r.pill === 'lang' ? t('conn2.lang') : t('conn2.view')}</span></td>
                      <td>{r.purpose}</td>
                      <td className="url" style={r.muted ? { color: 'var(--ink-3)' } : undefined}>{r.url}</td>
                      <td className="copycell">
                        {r.copy && (
                          <CopyIcon
                            title={`${t('c.copy')} ${r.purpose}`}
                            onClick={() => onCopy(r.copy ?? '')}
                          />
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>

          <div className="panel" style={{ gridColumn: 'span 12' }}>
            <div className="ph">
              <h2>{t('conn2.samples')}</h2>
              <span className="en">CURL</span>
              <div className="r chain-note">{t('conn2.authHint')}</div>
            </div>
            <div style={{ display: 'grid', gridTemplateColumns: '1fr 1fr' }}>
              <div className={`curl-col${domain === 'view' ? ' dim' : ''}`} style={{ borderRight: '1px solid var(--line-soft)' }}>
                <div className="small muted" style={{ padding: '9px 12px 0', fontFamily: 'var(--mono)', letterSpacing: '.04em' }}>{t('conn2.langSample')}</div>
                <div className="codeblock">
                  {shown.curl}
                  <CopyIcon title={t('c.copy')} onClick={() => onCopy(shown.curl)} />
                </div>
              </div>
              <div className={`curl-col${domain === 'lang' ? ' dim' : ''}`}>
                <div className="small muted" style={{ padding: '9px 12px 0', fontFamily: 'var(--mono)', letterSpacing: '.04em' }}>{t('conn2.viewSample')}</div>
                <div className="codeblock">
                  {viewCurl}
                  <CopyIcon title={t('c.copy')} onClick={() => onCopy(viewCurl)} />
                </div>
              </div>
            </div>
            <div className="verify-row">
              <button className="btn amber sm" disabled={verifying} onClick={runVerify}>
                {verifying ? t('conn.verifying') : t('conn.verify')}
              </button>
              {verifyResult && (verifyResult.models.ok
                ? <span className="row-status ok"><i />{t('conn.verifyModels')}</span>
                : <span className="row-status err"><i />{t('conn.verifyFailList', {
                    reason: verifyResult.models.error === 'offline'
                      ? t('conn.verifyOffline')
                      : t('conn.verifyHttp', { status: verifyResult.models.status ?? 0 }),
                  })}</span>)}
              {verifyResult?.models.ok && (verifyResult.gen.ok
                ? <span className="row-status ok"><i />{t('conn.verifyGen', { s: ((verifyResult.gen.ttft_ms ?? 0) / 1000).toFixed(1) })}</span>
                : <span className="row-status err"><i />{t('conn.verifyFailGen', {
                    reason: verifyResult.gen.error === 'offline' ? t('conn.verifyOffline') : verifyResult.gen.error ?? '—',
                  })}</span>)}
              <span className="note">{t('conn.verifyNote')}</span>
            </div>
          </div>

          <div className="panel" style={{ gridColumn: 'span 7' }}>
            <div className="ph">
              <h2>{t('conn.env')}</h2>
              <span className="en">SHELL</span>
            </div>
            <div className="codeblock" style={{ marginTop: 10 }}>
              {shown.env}
              <CopyButton lang={lang} className="btn ghost cpbtn cp" onClick={() => onCopy(shown.env)} />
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
              <div style={{ fontSize: 'var(--fs-sm)', color: 'var(--ink-2)', lineHeight: 1.6 }}>
                {snapshot.api_key_required ? t('conn.keyOn') : t('conn.keyOff')}
              </div>
              <div className="small muted" style={{ marginTop: 6, fontFamily: 'var(--mono)' }}>
                {snapshot.api_key_preview ? t('conn.keyPreview', { preview: snapshot.api_key_preview }) : t('set.keyEmpty')}
              </div>
              {revealed && <div className="codeblock" style={{ margin: '8px 0 0' }}>{revealed}</div>}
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
        </div>
      </div>
      {keyDialog && (
        <ConfirmDialog
          lang={lang}
          title={t(`dlg.key${keyDialog === 'enable' ? 'Enable' : keyDialog === 'disable' ? 'Disable' : 'Rotate'}.title` as I18nKey)}
          body={t(`dlg.key${keyDialog === 'enable' ? 'Enable' : keyDialog === 'disable' ? 'Disable' : 'Rotate'}.body` as I18nKey)}
          onClose={() => setKeyDialog(null)}
          actions={[
            { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setKeyDialog(null) },
            {
              label: t(`dlg.key${keyDialog === 'enable' ? 'Enable' : keyDialog === 'disable' ? 'Disable' : 'Rotate'}.confirm` as I18nKey),
              kind: 'amber',
              onClick: () => {
                const action = keyDialog;
                setKeyDialog(null);
                if (action === 'rotate') rotateNow();
                else toggleKeyNow();
              },
            },
          ]}
        />
      )}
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
