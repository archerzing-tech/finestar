import { useEffect, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { deleteRemoteHost, diagnose, fetchConfig, fetchRemoteFirewall, fetchRemoteHosts, fetchSnapshot, fetchTailscale, fetchUpdates, fixRemoteFirewall, installTailscale, openTailscaleLogin, postAction, saveRemoteHost, setActiveRemote, setPublicAccess, startTailscale, testRemoteHost, type RemoteHost, type TailscaleStatus, type UpdatesInfo } from '../api';
import InstallProgressBar, { isInstallActive, refreshInstallProgress, useInstallProgressMap } from '../InstallProgress';
import ConfirmDialog from '../ConfirmDialog';
import CopyButton from '../CopyButton';
import type { LanFirewall, Lang, ServiceSnapshot } from '../types';

// One-click chain state lives outside the component so it survives page switches.
interface ChainState {
  busy: boolean;
  msg: string | null;
}
let chainState: ChainState = { busy: false, msg: null };
const chainSubs = new Set<() => void>();
function updateChain(patch: Partial<ChainState>) {
  chainState = { ...chainState, ...patch };
  chainSubs.forEach((f) => f());
}
let chainRunning = false;
function useChainState(): ChainState {
  const [s, setS] = useState(chainState);
  useEffect(() => {
    const f = () => setS(chainState);
    chainSubs.add(f);
    f();
    return () => {
      chainSubs.delete(f);
    };
  }, []);
  return s;
}

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  demo: boolean;
  onCopy: (value: string) => void;
  onToast: (msg: string) => void;
  onSnapshot: (s: ServiceSnapshot) => void;
}

export default function Remote({ snapshot, lang, demo, onCopy, onToast, onSnapshot }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [ts, setTs] = useState<TailscaleStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [starting, setStarting] = useState(false);
  const [updates, setUpdates] = useState<UpdatesInfo | null>(null);
  const { busy: chainBusy, msg: chainMsg } = useChainState();
  const [remFw, setRemFw] = useState<LanFirewall | null>(null);
  const [tab, setTab] = useState<'host' | 'client'>('host');
  const [hosts, setHosts] = useState<RemoteHost[]>([]);
  const [servePort, setServePort] = useState(8443);
  const [editing, setEditing] = useState<{
    id?: string;
    name: string;
    root_url: string;
    api_key: string;
    clear_key: boolean;
    active: boolean;
  } | null>(null);
  const [hostBusy, setHostBusy] = useState(false);
  const [hostTests, setHostTests] = useState<Record<string, { testing?: boolean; ok?: boolean; label?: string }>>({});
  const [removeHost, setRemoveHost] = useState<RemoteHost | null>(null);
  const [funnelDialog, setFunnelDialog] = useState<{ enableKey: boolean; ack: boolean } | null>(null);
  const [funnelOff, setFunnelOff] = useState(false);
  const [funnelBusy, setFunnelBusy] = useState(false);
  const tsProgress = useInstallProgressMap();
  const installing = isInstallActive(tsProgress.tailscale);
  const tsPhase = tsProgress.tailscale?.phase ?? null;
  const tsUpdatedAt = tsProgress.tailscale?.updated_at ?? 0;

  const loadTs = async () => {
    if (demo) {
      setTs({ installed: true, running: true, logged_in: true, dns_name: 'studio-mac.otter-mesh.ts.net', ipv4: '100.101.102.103', version: '1.104.4', detail: null, auth_url: null });
      return;
    }
    setTs(await fetchTailscale());
    fetchUpdates().then(setUpdates);
  };

  useEffect(() => {
    loadTs();
    if (demo) {
      setHosts([
        { id: 'demo-1', name: lang === 'zh' ? '家里的工作站' : 'Home workstation', root_url: 'https://home-pc.tailxxxx.ts.net:8443', has_key: false, active: true },
        { id: 'demo-2', name: lang === 'zh' ? '办公室 Windows' : 'Office Windows', root_url: 'http://100.88.12.4:18400', has_key: true, active: false },
      ]);
      return;
    }
    fetchRemoteHosts().then(setHosts);
    fetchConfig().then((c) => {
      if (c?.serve_port) setServePort(c.serve_port);
    });
  }, [demo]);

  useEffect(() => {
    if (demo) return;
    if (!ts || !ts.auth_url) return;
    // While waiting for login, poll status so the UI updates after the user signs in.
    const timer = window.setInterval(loadTs, 3000);
    return () => window.clearInterval(timer);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [demo, ts?.auth_url]);

  useEffect(() => {
    if (demo) return;
    if (tsPhase === 'done' || tsPhase === 'failed') {
      loadTs();
      const t1 = window.setTimeout(loadTs, 1500);
      const t2 = window.setTimeout(loadTs, 4000);
      return () => {
        window.clearTimeout(t1);
        window.clearTimeout(t2);
      };
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [demo, tsPhase, tsUpdatedAt]);

  const install = async () => {
    if (demo) {
      onToast(t('rem.demoNote'));
      return;
    }
    if (installing) return;
    const res = await installTailscale();
    await refreshInstallProgress();
    if (res.ok) {
      if (res.started) onToast(t('prog.startedHint'));
    } else {
      onToast(`${t('rem.installFail')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const reopenLogin = async () => {
    if (demo) {
      onToast(t('rem.demoNote'));
      return;
    }
    setStarting(true);
    const res = await openTailscaleLogin();
    setStarting(false);
    if (!res.ok && res.error) onToast(`${t('rem.startFail')}：${res.error}`);
  };

  const startHost = async () => {
    if (demo) {
      onToast(t('rem.demoNote'));
      return;
    }
    setStarting(true);
    const res = await startTailscale();
    setStarting(false);
    if (res.ok) {
      if (res.data) setTs(res.data);
      onToast(t('rem.startHint'));
      for (const ms of [1200, 2500]) {
        await new Promise((r) => window.setTimeout(r, ms));
        await loadTs();
      }
    } else {
      onToast(`${t('rem.startFail')}${res.error ? `：${res.error}` : ''}`);
    }
    await loadTs();
  };

  const testHost = async (id: string) => {
    if (demo) {
      setHostTests((p) => ({
        ...p,
        [id]: { ok: id === 'demo-1', label: id === 'demo-1' ? t('rem.testOk') : t('rem.testUnreachable') },
      }));
      return;
    }
    setHostTests((p) => ({ ...p, [id]: { testing: true } }));
    const res = await testRemoteHost(id);
    const r = res.result;
    if (!res.ok || !r) {
      setHostTests((p) => ({ ...p, [id]: { ok: false, label: t('rem.testFail', { detail: res.error ?? '—' }) } }));
      return;
    }
    const label = r.ok
      ? t('rem.testOk')
      : r.category === 'unauthorized'
        ? t('rem.testUnauthorized')
        : r.category === 'timeout'
          ? t('rem.testTimeout')
          : r.category === 'entry'
            ? t('rem.testEntry', { detail: r.detail ?? '' })
            : t('rem.testUnreachable');
    setHostTests((p) => ({ ...p, [id]: { ok: r.ok, label } }));
  };

  const submitHost = async () => {
    if (!editing) return;
    if (demo) {
      onToast(t('rem.demoNote'));
      return;
    }
    setHostBusy(true);
    const savedRoot = editing.root_url.trim().replace(/\/+$/, '');
    const res = await saveRemoteHost({
      id: editing.id,
      name: editing.name,
      root_url: editing.root_url,
      api_key: editing.api_key || undefined,
      clear_key: editing.clear_key,
      active: editing.active,
    });
    setHostBusy(false);
    if (!res.ok) {
      onToast(res.error ?? t('toast.saveFailed', { error: 'unknown' }));
      return;
    }
    if (res.hosts) setHosts(res.hosts);
    setEditing(null);
    onToast(t('rem.hostSaved'));
    const saved = res.hosts?.find((h) => h.root_url === savedRoot);
    if (saved) void testHost(saved.id);
  };

  const makeActive = async (id: string) => {
    if (demo) {
      onToast(t('rem.demoNote'));
      return;
    }
    const res = await setActiveRemote(id);
    if (res.hosts) setHosts(res.hosts);
    if (res.ok) onToast(t('rem.activeSet'));
    else if (res.error) onToast(res.error);
  };

  const confirmRemoveHost = async () => {
    if (!removeHost) return;
    const id = removeHost.id;
    setRemoveHost(null);
    if (demo) {
      onToast(t('rem.demoNote'));
      return;
    }
    const res = await deleteRemoteHost(id);
    if (res.hosts) setHosts(res.hosts);
    if (res.ok) onToast(t('rem.hostRemoved'));
    else if (res.error) onToast(res.error);
  };

  const applyPublic = async (enabled: boolean, enableKey: boolean) => {
    if (demo) {
      onToast(t('rem.demoNote'));
      return;
    }
    setFunnelBusy(true);
    const res = await setPublicAccess(enabled, enableKey);
    setFunnelBusy(false);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(res.error);
    await loadTs();
  };

  const publicCandidate = `https://${ts?.dns_name ?? 'host'}:${servePort}`;

  const [confirmClose, setConfirmClose] = useState(false);
  const toggleNow = async (enabled: boolean) => {
    if (demo) {
      onToast(t('rem.demoNote'));
      return;
    }
    setBusy(true);
    const res = await postAction('/api/remote', { enabled });
    setBusy(false);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(res.error);
    await loadTs();
  };

  const toggle = (enabled: boolean) => {
    if (!enabled && snapshot.remote.enabled) {
      setConfirmClose(true);
      return;
    }
    return toggleNow(enabled);
  };

  const sleep = (ms: number) => new Promise((r) => window.setTimeout(r, ms));

  // All-in-one: install Tailscale, sign in, start the model service, then open remote access.
  // Stays on this page and shows each step inline.
  const oneClick = async () => {
    if (demo) {
      onToast(t('rem.demoNote'));
      return;
    }
    if (chainRunning) return;
    chainRunning = true;
    updateChain({ busy: true });
    const fail = (msg: string) => {
      updateChain({ msg });
      onToast(msg);
      // If the local model is available, let it explain the problem and next steps.
      void diagnose().then((res) => {
        if (res.ok && res.advice) {
          updateChain({ msg: `${msg}\n${t('rem.chainAdvice')}\n${res.advice}` });
        }
      });
    };
    try {
      updateChain({ msg: t('rem.chainCheck') });
      let cur = await fetchTailscale();
      setTs(cur);
      if (!cur) {
        fail(t('rem.chainTsUnknown'));
        return;
      }
      // Step 1: install the official Tailscale client when missing.
      if (!cur.installed) {
        updateChain({ msg: t('rem.chainInstalling') });
        const res = await installTailscale();
        if (!res.ok) {
          fail(`${t('rem.installFail')}${res.error ? `：${res.error}` : ''}`);
          return;
        }
        await refreshInstallProgress();
        const deadline = Date.now() + 10 * 60 * 1000;
        while (Date.now() < deadline) {
          await sleep(1500);
          const map = await refreshInstallProgress();
          const tp = map.tailscale;
          if (tp?.phase === 'failed') {
            fail(tp.error ?? tp.message ?? t('rem.installFail'));
            return;
          }
          cur = await fetchTailscale();
          if (cur?.installed) {
            setTs(cur);
            break;
          }
        }
        if (!cur?.installed) {
          fail(t('rem.installFail'));
          return;
        }
      }
      // Step 2: start Tailscale and wait for sign-in (the browser login page opens automatically).
      if (!(cur.running && cur.logged_in)) {
        updateChain({ msg: t('rem.chainLogin') });
        const res = await startTailscale();
        if (res.data) setTs(res.data);
        const deadline = Date.now() + 5 * 60 * 1000;
        while (Date.now() < deadline) {
          await sleep(2000);
          cur = await fetchTailscale();
          setTs(cur);
          if (cur && cur.running && cur.logged_in) break;
        }
        if (!cur || !cur.running || !cur.logged_in) {
          fail(t('rem.chainLoginWait'));
          return;
        }
      }
      // Step 3: start the model service when it is not running yet.
      let snap = await fetchSnapshot();
      if (snap) onSnapshot(snap);
      if (snap && snap.state !== 'available') {
        updateChain({ msg: t('rem.chainStarting') });
        const res = await postAction('/api/service/start');
        if (res.data) {
          snap = res.data;
          onSnapshot(res.data);
        }
        if (!res.ok) {
          fail(res.error ?? t('rem.chainStartFail'));
          return;
        }
        const deadline = Date.now() + 8 * 60 * 1000;
        while (Date.now() < deadline) {
          await sleep(2000);
          const next = await fetchSnapshot();
          if (next) {
            snap = next;
            onSnapshot(next);
          }
          if (next?.state === 'available') break;
          if (next && (next.state === 'unavailable' || next.state === 'stopped')) {
            fail(next.error ?? t('rem.chainStartFail'));
            return;
          }
        }
        if (snap?.state !== 'available') {
          fail(t('rem.chainStartFail'));
          return;
        }
      }
      // Step 4: open remote access.
      updateChain({ msg: t('rem.chainEnabling') });
      const res = await postAction('/api/remote', { enabled: true });
      if (res.data) onSnapshot(res.data);
      if (!res.ok) {
        fail(res.error ?? t('rem.chainEnableFail'));
        return;
      }
      // Step 5: on Windows, check that inbound traffic on the remote port is allowed; fix once if not.
      let fw = await fetchRemoteFirewall();
      if (fw && fw.firewall && (fw.blocked || !fw.allowed)) {
        updateChain({ msg: t('rem.chainFwFixing') });
        const fixed = await fixRemoteFirewall();
        if (fixed.ok) fw = fixed.data ?? (await fetchRemoteFirewall());
      }
      setRemFw(fw);
      if (fw && fw.firewall && (fw.blocked || !fw.allowed)) {
        updateChain({ msg: t('rem.chainFwBlocked') });
      } else {
        updateChain({ msg: t('rem.chainDone') });
        onToast(t('rem.chainDone'));
      }
      await loadTs();
    } finally {
      updateChain({ busy: false });
      chainRunning = false;
    }
  };

  useEffect(() => {
    if (demo || snapshot.remote.state !== 'on') {
      setRemFw(null);
      return;
    }
    let alive = true;
    const load = () => {
      fetchRemoteFirewall().then((fw) => {
        if (alive) setRemFw(fw);
      });
    };
    load();
    const timer = window.setInterval(load, 15000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [demo, snapshot.remote.state]);

  const [fwBusy, setFwBusy] = useState(false);
  const fixFw = async () => {
    if (demo) return;
    setFwBusy(true);
    const res = await fixRemoteFirewall();
    setFwBusy(false);
    if (res.ok) setRemFw(res.data ?? (await fetchRemoteFirewall()));
    else if (res.error) onToast(res.error);
  };

  const remoteState = snapshot.remote.state;
  const stateLabel =
    remoteState === 'on'
      ? t('rem.stateOn')
      : remoteState === 'paused'
        ? t('rem.statePaused')
        : remoteState === 'unavailable'
          ? t('rem.stateUnavailable')
          : t('rem.stateOff');
  const stateClass = remoteState === 'on' ? 'on' : remoteState === 'paused' ? 'on' : remoteState === 'unavailable' ? 'warn' : 'off';

  const tsReady = ts?.installed && ts.running && ts.logged_in;
  const canEnable = snapshot.remote.enabled || demo || tsReady === true;
  const remoteMode = snapshot.remote.mode;

  return (
    <section className="screen" id="screen-remote">
      <div className="pagehead">
        <h1>{t('rem.title')}</h1>
        <span className="tag">REMOTE · 01</span>
        <span className="sub">{t('rem.sub')}</span>
        <div className="right">
          <button className="btn ghost" onClick={loadTs}>
            {t('rem.recheck')}
          </button>
        </div>
      </div>
      <div className="pagescroll">
      {demo && <div className="banner warn">{t('rem.demoNote')}</div>}
      <div className="tabs" role="tablist">
        <button type="button" role="tab" aria-selected={tab === 'host'} className={tab === 'host' ? 'on' : ''} onClick={() => setTab('host')}>{t('rem.tabHost')}</button>
        <button type="button" role="tab" aria-selected={tab === 'client'} className={tab === 'client' ? 'on' : ''} onClick={() => setTab('client')}>{t('rem.tabClient')}</button>
      </div>
      {tab === 'host' && (
      <div className="grid">
        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('rem.tsTitle')}</h2>
            <span className="en">SERVE</span>
            <div className="r">
              <span className={`pill ${stateClass}`}>
                {snapshot.remote.enabled && (
                  <i
                    aria-hidden="true"
                    style={{
                      display: 'inline-block',
                      width: 6,
                      height: 6,
                      borderRadius: '50%',
                      background: 'currentColor',
                      marginRight: 5,
                      verticalAlign: 'middle',
                    }}
                  />
                )}
                {stateLabel}
              </span>
              {remoteState === 'on' && (
                <span className="pill strata" style={{ marginLeft: 6 }}>
                  {remoteMode === 'direct' ? t('rem.modeDirect') : t('rem.modeServe')}
                </span>
              )}
              {snapshot.public_enabled && (
                <span className="pill warn" style={{ marginLeft: 6 }}>{t('rem.publicTag')}</span>
              )}
            </div>
          </div>
          <div className="pb" style={{ display: 'flex', alignItems: 'center', gap: 14, padding: '12px 14px' }}>
            <div style={{ flex: 1, minWidth: 0 }}>
              {remoteState === 'on' && snapshot.remote_base_url ? (
                <>
                  <div className="small muted">{t('rem.urlTitle')}</div>
                  <div style={{ display: 'flex', alignItems: 'center', gap: 6, minWidth: 0 }}>
                    <div className="remoteurl" style={{ minWidth: 0 }}>{snapshot.remote_base_url}</div>
                    <CopyButton lang={lang} onClick={() => onCopy(snapshot.remote_base_url ?? '')} />
                  </div>
                  {snapshot.remote.detail && (
                    <div className="small muted" style={{ marginTop: 4 }}>
                      {snapshot.remote.detail}
                    </div>
                  )}
                </>
              ) : (
                <>
                  <div className="small muted">
                    {remoteState === 'paused' ? t('rem.urlPaused') : remoteState === 'unavailable' ? t('rem.urlUnavailable') : t('rem.urlEmpty')}
                  </div>
                  {snapshot.remote.detail && (
                    <div className="small" style={{ marginTop: 4, color: remoteState === 'unavailable' ? '#E08A78' : 'var(--ink-2)' }}>
                      {snapshot.remote.detail}
                    </div>
                  )}
                </>
              )}
            </div>
            <button
              className={`btn ${snapshot.remote.enabled ? 'ghost' : 'amber'}`}
              disabled={busy || chainBusy || (!snapshot.remote.enabled && !canEnable && !ts?.installed && !ts)}
              onClick={() => (snapshot.remote.enabled ? toggle(false) : oneClick())}
            >
              {snapshot.remote.enabled
                ? t('rem.disable')
                : chainBusy
                  ? t('rem.chainBusy')
                  : tsReady
                    ? t('rem.enable')
                    : t('rem.enableOneClick')}
            </button>
          </div>
          {chainMsg && (
            <div className="note" style={{ margin: '0 12px 8px', paddingTop: 0, borderTop: 0, whiteSpace: 'pre-line', color: chainBusy ? 'var(--ink-2)' : '#E6BF6E' }}>
              {chainMsg}
            </div>
          )}
          {remoteState === 'on' && snapshot.remote.fallback_reason && (
            <div className="note" style={{ margin: '0 12px 6px', paddingTop: 0, borderTop: 0, color: '#E6BF6E' }}>
              {t('rem.fallbackNote', { reason: snapshot.remote.fallback_reason })}
            </div>
          )}
          {remoteState === 'on' && remoteMode === 'direct' && (
            <div className="note" style={{ margin: '0 12px 12px', paddingTop: 0, borderTop: 0 }}>
              {t('rem.directNote')}
            </div>
          )}
          {remoteState === 'on' && remFw && remFw.firewall && (remFw.blocked || !remFw.allowed) && (
            <div className="note" style={{ margin: '0 12px 8px', paddingTop: 0, borderTop: 0, color: '#E6BF6E' }}>
              <div>{t('rem.fwBlocked')}</div>
              <button className="btn amber sm" disabled={fwBusy} onClick={fixFw} style={{ marginTop: 6 }}>
                {fwBusy ? t('rem.fwFixing') : t('rem.fwFix')}
              </button>
            </div>
          )}
          <details className="rem-funnel">
            <summary>
              <span>{t('rem.funnelHead')}</span>
              <span className="r">
                <span className={`pill ${snapshot.public_enabled ? 'warn' : 'off'}`}>
                  {snapshot.public_enabled ? t('rem.funnelOn') : t('rem.funnelOff')}
                </span>
              </span>
            </summary>
            <div className="rem-funnel-body">
              <div className="mk-toggle-row">
                <span>{t('rem.funnelHead')}</span>
                <button
                  className={`sw${snapshot.public_enabled ? ' on' : ''}`}
                  disabled={funnelBusy}
                  onClick={() => (snapshot.public_enabled ? setFunnelOff(true) : setFunnelDialog({ enableKey: false, ack: false }))}
                >
                  <i />
                </button>
              </div>
              <div className="note" style={{ margin: '0', paddingTop: 6 }}>{t('rem.funnelDesc')}</div>
              {!snapshot.remote.enabled && (
                <div className="small" style={{ marginTop: 6, color: 'var(--warn)' }}>{t('rem.funnelNeedRemote')}</div>
              )}
            </div>
          </details>
        </div>

        <div className="panel" style={{ gridColumn: 'span 6' }}>
          <div className="ph">
            <h2>{t('rem.tsTitle')}</h2>
            <span className="en">CLIENT</span>
          </div>
          {ts === null ? (
            <div className="pb small muted" style={{ padding: 12 }}>
              …
            </div>
          ) : !ts.installed ? (
            <div className="pb" style={{ padding: 12 }}>
              <div className="banner err" style={{ margin: 0 }}>
                {t('rem.tsMissing')}
              </div>
              <div className="rowflex" style={{ marginTop: 10, flexWrap: 'wrap' }}>
                <button className="btn amber sm" disabled={installing} onClick={install}>
                  {installing ? t('rem.installing') : t('rem.installBtn')}
                </button>
                <button className="btn ghost sm" disabled={installing} onClick={loadTs}>
                  {t('rem.recheck')}
                </button>
              </div>
              {installing && (
                <div style={{ marginTop: 10 }}>
                  <InstallProgressBar component="tailscale" progress={tsProgress} lang={lang} />
                </div>
              )}
              <div className="note" style={{ marginTop: 8, paddingTop: 0, borderTop: 0 }}>
                {t('rem.installHint')}
              </div>
            </div>
          ) : (
            <div style={{ paddingTop: 4 }}>
              <div className="kv">
                <span className="k">{t('mod.version')}</span>
                <span className="v">{ts.version ?? '—'}</span>
              </div>
              <div className="kv">
                <span className="k">{t('rem.tsInstalled')}</span>
                <span className="v" style={{ color: ts.installed ? '#8FBF6A' : '#E08A78' }}>
                  {ts.installed ? t('rem.tsInstalled') : t('rem.tsNotInstalled')}
                </span>
              </div>
              <div className="kv">
                <span className="k">{t('rem.tsRunning')}</span>
                <span className="v" style={{ color: ts.running ? '#8FBF6A' : '#E6BF6E' }}>
                  {ts.running ? 'Running' : 'Stopped'}
                </span>
              </div>
              <div className="kv">
                <span className="k">{t('rem.tsLoggedIn')}</span>
                <span className="v" style={{ color: ts.logged_in ? '#8FBF6A' : '#E6BF6E' }}>
                  {ts.logged_in ? 'yes' : 'no'}
                </span>
              </div>
              <div className="kv">
                <span className="k">{t('rem.tsDns')}</span>
                <span className="v">{ts.dns_name ?? '—'}</span>
              </div>
              <div className="kv">
                <span className="k">{t('rem.tsIp')}</span>
                <span className="v">{ts.ipv4 ?? '—'}</span>
              </div>
              {ts.detail && (
                <div className="kv">
                  <span className="k">{t('rem.tsDetail')}</span>
                  <span className="v" style={{ color: '#E6BF6E' }}>
                    {ts.detail}
                  </span>
                </div>
              )}
              {ts.installed && !tsReady && (
                <div className="kv" style={{ flexWrap: 'wrap' }}>
                  <span className="k">{t('rem.tsRunning')}</span>
                  <span className="v" style={{ display: 'flex', gap: 8, flexWrap: 'wrap', fontFamily: 'inherit' }}>
                    <button
                      className="btn amber sm"
                      disabled={starting}
                      onClick={() => (ts.auth_url ? reopenLogin() : startHost())}
                    >
                      {starting ? t('rem.starting') : ts.auth_url ? t('rem.openLogin') : t('rem.startBtn')}
                    </button>
                  </span>
                </div>
              )}
              {ts.installed && ts.auth_url && (
                <>
                  <div className="kv" style={{ flexWrap: 'wrap' }}>
                    <span className="k">{t('rem.loginUrl')}</span>
                    <span className="v" style={{ display: 'flex', alignItems: 'center', gap: 8, flexWrap: 'wrap', fontFamily: 'var(--mono)', wordBreak: 'break-all' }}>
                      {ts.auth_url}
                      <CopyButton lang={lang} onClick={() => onCopy(ts.auth_url ?? '')} />
                    </span>
                  </div>
                  <div className="note" style={{ margin: '8px 12px 0', paddingTop: 8 }}>
                    {t('rem.loginHint')}
                  </div>
                </>
              )}
              <div className="kv" style={{ flexWrap: 'wrap' }}>
                <span className="k">{t('upd.title')}</span>
                <span className="v" style={{ color: updates?.tailscale.update_available ? '#E6BF6E' : '#8FBF6A', fontFamily: 'inherit' }}>
                  {updates?.tailscale.update_available
                    ? t('upd.available', { latest: updates.tailscale.latest ?? '' })
                    : t('upd.latest')}
                </span>
                {(updates?.tailscale.update_available || installing) && (
                  <button className="btn amber sm" disabled={installing} onClick={install} style={{ flex: 'none' }}>
                    {installing ? t('upd.updating') : t('upd.update')}
                  </button>
                )}
                {installing && <InstallProgressBar component="tailscale" progress={tsProgress} lang={lang} />}
              </div>
            </div>
          )}
        </div>

        <div className="panel" style={{ gridColumn: 'span 6' }}>
          <div className="ph">
            <h2>{t('rem.howTitle')}</h2>
            <span className="en">NOTES</span>
          </div>
          <div className="pb" style={{ fontSize: 'var(--fs-sm)', color: 'var(--ink-2)', lineHeight: 1.75 }}>
            <div>1. {t('rem.how1')}</div>
            <div>2. {t('rem.how2')}</div>
            <div>3. {t('rem.how3')}</div>
          </div>
        </div>
      </div>
      )}
      {tab === 'client' && (
      <div className="grid">
        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('rem.hostsTitle')}</h2>
            <span className="en">CLIENT</span>
            <div className="r">
              <button
                className="btn amber sm"
                onClick={() => setEditing({ name: '', root_url: '', api_key: '', clear_key: false, active: hosts.length === 0 })}
              >
                {t('rem.addHost')}
              </button>
            </div>
          </div>
          {hosts.length === 0 && <div className="pb small muted">{t('rem.hostsEmpty')}</div>}
          {hosts.map((h) => (
            <div className="host-card" key={h.id}>
              <div className="host-main">
                <div className="host-name">
                  {h.name}
                  {h.active && <span className="pill on">{t('rem.activeTag')}</span>}
                </div>
                <div className="host-url">{h.root_url}</div>
                <div className="small muted">{h.has_key ? t('rem.keySaved') : t('rem.keyNeeded')}</div>
                {hostTests[h.id]?.label && (
                  <div className={`row-status ${hostTests[h.id].ok ? 'ok' : 'err'}`}><i />{hostTests[h.id].label}</div>
                )}
              </div>
              <div className="host-acts">
                <button className="btn ghost sm" onClick={() => testHost(h.id)}>
                  {hostTests[h.id]?.testing ? t('rem.testing') : t('rem.testHost')}
                </button>
                {!h.active && (
                  <button className="btn ghost sm" onClick={() => makeActive(h.id)}>
                    {t('rem.setActive')}
                  </button>
                )}
                <button
                  className="btn ghost sm"
                  onClick={() => setEditing({ id: h.id, name: h.name, root_url: h.root_url, api_key: '', clear_key: false, active: false })}
                >
                  {t('rem.editHost')}
                </button>
                <button className="btn ghost sm" onClick={() => setRemoveHost(h)}>
                  {t('rem.removeHost')}
                </button>
              </div>
            </div>
          ))}
          {editing && (
            <div className="host-form">
              <div className="formgrid settings-form">
                <div className="field">
                  <label>{t('rem.hostName')}</label>
                  <input
                    type="text"
                    value={editing.name}
                    placeholder={t('rem.hostNamePh')}
                    onChange={(e) => setEditing({ ...editing, name: e.target.value })}
                  />
                </div>
                <div className="field">
                  <label>{t('rem.hostUrl')}</label>
                  <input
                    type="text"
                    value={editing.root_url}
                    placeholder={t('rem.hostUrlPh')}
                    onChange={(e) => setEditing({ ...editing, root_url: e.target.value })}
                  />
                </div>
                <div className="field">
                  <label>{t('rem.hostKey')}</label>
                  <input
                    type="password"
                    value={editing.api_key}
                    placeholder={editing.id ? t('rem.hostKeyKeep') : t('rem.hostKeyPh')}
                    onChange={(e) => setEditing({ ...editing, api_key: e.target.value })}
                  />
                </div>
                <div className="field" style={{ display: 'flex', flexDirection: 'column', gap: 8, justifyContent: 'end' }}>
                  <label className="check-row">
                    <input
                      type="checkbox"
                      checked={editing.active}
                      onChange={(e) => setEditing({ ...editing, active: e.target.checked })}
                    />
                    <span>{t('rem.setActive')}</span>
                  </label>
                  {editing.id && (
                    <label className="check-row">
                      <input
                        type="checkbox"
                        checked={editing.clear_key}
                        onChange={(e) => setEditing({ ...editing, clear_key: e.target.checked, api_key: e.target.checked ? '' : editing.api_key })}
                      />
                      <span>{t('rem.hostKeyClear')}</span>
                    </label>
                  )}
                </div>
              </div>
              <div className="formactions">
                <button className="btn ghost" onClick={() => setEditing(null)}>{t('rem.hostCancel')}</button>
                <button className="btn amber" disabled={hostBusy || !editing.root_url.trim()} onClick={submitHost}>
                  {hostBusy ? t('c.saving') : t('rem.hostSave')}
                </button>
              </div>
            </div>
          )}
          <div className="note" style={{ margin: '0 12px 12px', paddingTop: 8 }}>{t('rem.remoteHint')}</div>
        </div>
      </div>
      )}
      </div>
      {funnelDialog && (
        <ConfirmDialog
          lang={lang}
          title={t('dlg.funnelOn.title')}
          body={`${t('dlg.funnelOn.body')} ${publicCandidate}`}
          onClose={() => { if (!funnelBusy) setFunnelDialog(null); }}
          actions={[
            { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setFunnelDialog(null) },
            {
              label: funnelBusy ? t('dlg.working') : t('dlg.funnelOn.confirm'),
              kind: 'amber',
              disabled: funnelBusy || (!funnelDialog.enableKey && !funnelDialog.ack),
              onClick: () => {
                const enableKey = funnelDialog.enableKey || snapshot.api_key_required;
                setFunnelDialog(null);
                void applyPublic(true, enableKey);
              },
            },
          ]}
        >
          <div className="funnel-opts">
            <div className="small" style={{ lineHeight: 1.6 }}>{t('dlg.funnelOn.warn')}</div>
            <label className="check-row">
              <input
                type="checkbox"
                checked={funnelDialog.enableKey || snapshot.api_key_required}
                disabled={snapshot.api_key_required}
                onChange={(e) => setFunnelDialog({ ...funnelDialog, enableKey: e.target.checked })}
              />
              <span>{t('dlg.funnelOn.keyLabel')}</span>
            </label>
            <div className="small muted">{t('dlg.funnelOn.keyHint')}</div>
            {!funnelDialog.enableKey && !snapshot.api_key_required && (
              <label className="check-row" style={{ marginTop: 10 }}>
                <input
                  type="checkbox"
                  checked={funnelDialog.ack}
                  onChange={(e) => setFunnelDialog({ ...funnelDialog, ack: e.target.checked })}
                />
                <span>{t('dlg.funnelOn.ack')}</span>
              </label>
            )}
          </div>
        </ConfirmDialog>
      )}
      {funnelOff && (
        <ConfirmDialog
          lang={lang}
          title={t('dlg.funnelOff.title')}
          body={t('dlg.funnelOff.body')}
          onClose={() => setFunnelOff(false)}
          actions={[
            { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setFunnelOff(false) },
            {
              label: t('dlg.funnelOff.confirm'),
              kind: 'amber',
              onClick: () => { setFunnelOff(false); void applyPublic(false, false); },
            },
          ]}
        />
      )}
      {removeHost && (
        <ConfirmDialog
          lang={lang}
          title={t('rem.hostRemoveTitle', { name: removeHost.name })}
          body={t('rem.hostRemoveBody')}
          onClose={() => setRemoveHost(null)}
          actions={[
            { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setRemoveHost(null) },
            { label: t('rem.hostRemoveConfirm'), kind: 'err', onClick: confirmRemoveHost },
          ]}
        />
      )}
      {confirmClose && (
        <ConfirmDialog
          lang={lang}
          title={t('dlg.closeRemote.title')}
          body={t('dlg.closeRemote.body')}
          onClose={() => setConfirmClose(false)}
          actions={[
            { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setConfirmClose(false) },
            { label: t('dlg.closeRemote.confirm'), kind: 'amber', onClick: () => { setConfirmClose(false); toggleNow(false); } },
          ]}
        />
      )}
    </section>
  );
}
