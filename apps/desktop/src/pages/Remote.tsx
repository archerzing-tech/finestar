import { useEffect, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { diagnose, fetchRemoteFirewall, fetchSnapshot, fetchTailscale, fetchUpdates, fixRemoteFirewall, installTailscale, openTailscaleLogin, postAction, startTailscale, type TailscaleStatus, type UpdatesInfo } from '../api';
import InstallProgressBar, { isInstallActive, refreshInstallProgress, useInstallProgressMap } from '../InstallProgress';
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

  const toggle = async (enabled: boolean) => {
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
  const stateClass = remoteState === 'on' ? 'on' : remoteState === 'paused' ? 'warn' : remoteState === 'unavailable' ? 'err' : 'off';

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
      <div className="grid">
        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('rem.tsTitle')}</h2>
            <span className="en">SERVE</span>
            <div className="r">
              <span className={`pill ${stateClass}`}>{stateLabel}</span>
              {remoteState === 'on' && (
                <span className="pill strata" style={{ marginLeft: 6 }}>
                  {remoteMode === 'direct' ? t('rem.modeDirect') : t('rem.modeServe')}
                </span>
              )}
            </div>
          </div>
          <div className="pb" style={{ display: 'flex', alignItems: 'center', gap: 14, padding: '12px 14px' }}>
            <div style={{ flex: 1, minWidth: 0 }}>
              {remoteState === 'on' && snapshot.remote_base_url ? (
                <>
                  <div className="small muted">{t('rem.urlTitle')}</div>
                  <div className="remoteurl">{snapshot.remote_base_url}</div>
                  {snapshot.remote.detail && (
                    <div className="small muted" style={{ marginTop: 4 }}>
                      {snapshot.remote.detail}
                    </div>
                  )}
                  <CopyButton lang={lang} onClick={() => onCopy(snapshot.remote_base_url ?? '')} style={{ marginTop: 8 }} />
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
              <button className="btn amber" disabled={fwBusy} onClick={fixFw} style={{ marginTop: 6, fontSize: 11, padding: '4px 10px' }}>
                {fwBusy ? t('rem.fwFixing') : t('rem.fwFix')}
              </button>
            </div>
          )}
          <div className="note" style={{ margin: '0 12px 12px', paddingTop: 8 }}>
            {t('rem.funnelNote')}
          </div>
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
                <button className="btn amber" disabled={installing} onClick={install} style={{ fontSize: 11, padding: '5px 10px' }}>
                  {installing ? t('rem.installing') : t('rem.installBtn')}
                </button>
                <button className="btn ghost" disabled={installing} onClick={loadTs} style={{ fontSize: 11, padding: '5px 10px' }}>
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
                      className="btn amber"
                      disabled={starting}
                      onClick={() => (ts.auth_url ? reopenLogin() : startHost())}
                      style={{ fontSize: 11, padding: '5px 10px' }}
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
                  <button className="btn amber" disabled={installing} onClick={install} style={{ fontSize: 11, padding: '4px 9px', flex: 'none' }}>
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
          <div className="pb" style={{ fontSize: 12, color: 'var(--ink-2)', lineHeight: 1.75 }}>
            <div>1. {t('rem.how1')}</div>
            <div>2. {t('rem.how2')}</div>
            <div>3. {t('rem.how3')}</div>
          </div>
        </div>
      </div>
      </div>
    </section>
  );
}
