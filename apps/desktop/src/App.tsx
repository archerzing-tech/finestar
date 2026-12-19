import { useEffect, useRef, useState } from 'react';
import { translate, type I18nKey } from './i18n';
import { demoSnapshot, type DemoMode } from './demo';
import { checkAppUpdate, fetchConfig, fetchSnapshot, postAction, saveConfig, type AppUpdateInfo } from './api';
import { useInstallProgressMap } from './InstallProgress';
import DownloadCenter from './DownloadCenter';
import Overview from './pages/Overview';
import Board from './pages/Board';
import Models from './pages/Models';
import Remote from './pages/Remote';
import Connect from './pages/Connect';
import Activity from './pages/Activity';
import Settings from './pages/Settings';
import type { Lang, Page, ServiceSnapshot } from './types';

const NAV: Page[] = ['overview', 'board', 'models', 'remote', 'connect', 'activity', 'settings'];
const STARTING = ['preparing', 'starting', 'loading_model'];

type AppWindow = {
  minimize: () => Promise<void>;
  toggleMaximize: () => Promise<void>;
  close: () => Promise<void>;
};

function appWindow(): AppWindow | null {
  const w = window as unknown as { __TAURI__?: { window?: { getCurrentWindow?: () => AppWindow } } };
  try {
    return w.__TAURI__?.window?.getCurrentWindow?.() ?? null;
  } catch {
    return null;
  }
}

const HAS_TAURI_WINDOW = !!appWindow();
const IS_MAC = /Mac/i.test(navigator.userAgent);
const IS_WINDOWS = /Windows/i.test(navigator.userAgent);
const CUSTOM_HEADER = HAS_TAURI_WINDOW && (IS_MAC || IS_WINDOWS);

function initialPage(): Page {
  const h = window.location.hash.replace('#', '');
  return NAV.includes(h as Page) ? (h as Page) : 'overview';
}

function initialLang(): Lang {
  const stored = localStorage.getItem('finestar.lang');
  if (stored === 'zh' || stored === 'en') return stored;
  return navigator.language.toLowerCase().startsWith('zh') ? 'zh' : 'zh';
}

function offlineSnapshot(): ServiceSnapshot {
  return {
    state: 'unavailable',
    host_name: '—',
    platform: '—',
    version: '—',
    model_name: '',
    model_path: null,
    uptime_seconds: null,
    local_base_url: '',
    lan_base_url: null,
    lan_base_url_v6: null,
    remote_base_url: null,
    remote: { enabled: false, state: 'off', detail: null },
    api_key_required: false,
    api_key_preview: null,
    autostart_app: false,
    autostart_service: false,
    public_enabled: false,
    live: null,
    resources: null,
    recent_requests: [],
    logs: [],
    error: 'offline',
    start_elapsed_secs: null,
  };
}

const DEMO_ALLOWED =
  new URLSearchParams(window.location.search).get('demo') === '1' || localStorage.getItem('finestar.demo') === '1';

export default function App() {
  const [page, setPageState] = useState<Page>(initialPage);
  const [lang, setLang] = useState<Lang>(initialLang);
  const [demoMode, setDemoMode] = useState<DemoMode>('running');
  const [toast, setToast] = useState('');
  const [appUpdate, setAppUpdate] = useState<AppUpdateInfo | null>(null);
  const [real, setReal] = useState<boolean | null>(null);
  const [live, setLive] = useState<ServiceSnapshot | null>(null);
  const [busy, setBusy] = useState(false);
  const [startPending, setStartPending] = useState(false);
  const installProgress = useInstallProgressMap();
  const prevInstallRef = useRef<typeof installProgress | null>(null);

  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const setPage = (p: Page) => {
    setPageState(p);
    window.history.replaceState(null, '', `#${p}`);
  };

  useEffect(() => {
    const onHash = () => setPageState(initialPage());
    window.addEventListener('hashchange', onHash);
    return () => window.removeEventListener('hashchange', onHash);
  }, []);

  useEffect(() => {
    let alive = true;
    (async () => {
      const s = await fetchSnapshot();
      if (!alive) return;
      if (s) {
        setLive(s);
        setReal(true);
      } else {
        setReal(false);
      }
    })();
    return () => {
      alive = false;
    };
  }, []);

  const liveStarting = !!live && STARTING.includes(live.state);
  useEffect(() => {
    if (real !== true) return;
    let alive = true;
    const timer = window.setInterval(async () => {
      const s = await fetchSnapshot();
      if (!alive) return;
      if (s) {
        setLive(s);
      } else {
        setReal(false);
        setLive(null);
      }
    }, liveStarting || startPending ? 800 : 1500);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [real, liveStarting, startPending]);

  const demo = DEMO_ALLOWED && real === false;
  const snapshot = real === true && live ? live : demo ? demoSnapshot(demoMode) : offlineSnapshot();
  const running = snapshot.state === 'available';
  const starting = STARTING.includes(snapshot.state);

  const showToast = (msg: string) => {
    setToast(msg);
    window.clearTimeout((window as unknown as { __toastT?: number }).__toastT);
    (window as unknown as { __toastT?: number }).__toastT = window.setTimeout(() => setToast(''), 2800);
  };

  const updateCheckedRef = useRef(false);
  useEffect(() => {
    if (real !== true || updateCheckedRef.current) return;
    updateCheckedRef.current = true;
    checkAppUpdate().then((info) => {
      if (!info) return;
      setAppUpdate(info);
      if (info.available && info.latest_version) {
        showToast(translate(lang, 'upd.appAvailable', { latest: info.latest_version }));
      }
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [real]);

  useEffect(() => {
    if (!startPending || real !== true) return;
    if (running) {
      setStartPending(false);
      showToast(t('toast.ready'));
    } else if (!starting && snapshot.error) {
      setStartPending(false);
      showToast(snapshot.error);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [startPending, snapshot.state, snapshot.error, running, starting, real]);

  // Tailscale / Strata installs run in the backend; notify completion from any page and
  // keep progress polling alive even while the user switches pages.
  useEffect(() => {
    const prev = prevInstallRef.current;
    if (prev) {
      const check = (component: 'tailscale' | 'strata', failKey: I18nKey, doneKey: I18nKey) => {
        const before = prev[component];
        const after = installProgress[component];
        if (!after || (after.phase !== 'done' && after.phase !== 'failed')) return;
        const changed = !before || before.phase !== after.phase || before.updated_at !== after.updated_at;
        if (!changed) return;
        const sep = lang === 'zh' ? '：' : ': ';
        if (after.phase === 'done') showToast(lang === 'zh' && after.message ? after.message : t(doneKey));
        else showToast(`${t(failKey)}${after.error ? `${sep}${after.error}` : ''}`);
      };
      check('tailscale', 'rem.installFail', 'rem.installDone');
      check('strata', 'mod.installFail', 'mod.installDone');
      const beforeLlama = prev.llamacpp;
      const afterLlama = installProgress.llamacpp;
      if (afterLlama && (afterLlama.phase === 'done' || afterLlama.phase === 'failed')) {
        const changed = !beforeLlama || beforeLlama.phase !== afterLlama.phase || beforeLlama.updated_at !== afterLlama.updated_at;
        if (changed) {
          const sep = lang === 'zh' ? '：' : ': ';
          if (afterLlama.phase === 'done') showToast(lang === 'zh' && afterLlama.message ? afterLlama.message : t('mod.llamaInstallDone'));
          else showToast(`${t('mod.llamaInstallFail')}${afterLlama.error ? `${sep}${afterLlama.error}` : ''}`);
        }
      }
    }
    prevInstallRef.current = installProgress;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [installProgress]);

  const copy = (value: string) => {
    navigator.clipboard?.writeText(value).catch(() => undefined);
    showToast(t('toast.copied', { value: value.length > 60 ? `${value.slice(0, 60)}…` : value }));
  };

  const changeLang = (next: Lang) => {
    setLang(next);
    localStorage.setItem('finestar.lang', next);
    if (real === true) {
      fetchConfig().then((cfg) => {
        if (cfg && cfg.language !== next) {
          saveConfig({ ...cfg, language: next }).then((res) => {
            if (res.data) setLive(res.data);
          });
        }
      });
    }
  };

  const toggleLang = () => changeLang(lang === 'zh' ? 'en' : 'zh');

  const start = async () => {
    if (busy) return;
    if (real === false) {
      if (!demo) {
        showToast(t('app.offline'));
        return;
      }
      setDemoMode('running');
      showToast(t('toast.started'));
      return;
    }
    if (real !== true) return;
    setBusy(true);
    setStartPending(true);
    setLive((prev) => (prev ? { ...prev, state: 'preparing', error: null, start_elapsed_secs: 0 } : prev));
    const res = await postAction('/api/service/start');
    setBusy(false);
    if (res.ok) {
      if (res.data && (res.data.state === 'available' || STARTING.includes(res.data.state))) setLive(res.data);
      showToast(t('toast.started'));
    } else {
      setStartPending(false);
      if (res.data) setLive(res.data);
      showToast(res.error ?? t('svc.unavailableTitle'));
    }
  };

  const stop = async () => {
    if (busy) return;
    if (real === false) {
      if (!demo) {
        showToast(t('app.offline'));
        return;
      }
      setDemoMode('stopped');
      showToast(t('toast.stopped'));
      return;
    }
    if (real !== true) return;
    setBusy(true);
    const res = await postAction('/api/service/stop');
    setBusy(false);
    if (res.data) setLive(res.data);
    if (res.ok) showToast(t('toast.stopped'));
    else showToast(res.error ?? 'stop failed');
  };

  const diagnostics = () => {
    const text = [
      `FineStar ${snapshot.version} · ${snapshot.host_name} · ${snapshot.platform}`,
      `state=${snapshot.state} model=${snapshot.model_name}`,
      `local=${snapshot.local_base_url} lan=${snapshot.lan_base_url ?? 'none'} lan6=${snapshot.lan_base_url_v6 ?? 'none'} remote=${snapshot.remote_base_url ?? 'off'}`,
      `api_key=${snapshot.api_key_required ? 'required' : 'off'} error=${snapshot.error ?? 'none'}`,
      '',
      ...snapshot.logs.slice(0, 20).map((l) => `${l.ts} ${l.level} ${l.component} ${l.event} ${l.message}`),
    ].join('\n');
    copy(text);
  };

  const winAction = (action: 'minimize' | 'toggleMaximize' | 'close') => {
    const w = appWindow();
    if (!w) return;
    w[action]().catch(() => undefined);
  };

  const titleKey: I18nKey = running ? 'top.running' : starting ? 'top.starting' : 'top.stopped';
  const powerLabel = running ? t('power.stop') : starting || busy ? t('power.starting') : t('power.start');

  return (
    <div className="app">
      <div className="topbar" {...(CUSTOM_HEADER ? { 'data-tauri-drag-region': 'deep' } : {})}>
        <div className={`lights${CUSTOM_HEADER ? ' live' : ''}`}>
          {CUSTOM_HEADER ? (
            <>
              <button className="wbtn close" onClick={() => winAction('close')} aria-label={t('win.close')} title={t('win.close')}>
                <span>×</span>
              </button>
              <button className="wbtn min" onClick={() => winAction('minimize')} aria-label={t('win.minimize')} title={t('win.minimize')}>
                <span>–</span>
              </button>
              <button className="wbtn max" onClick={() => winAction('toggleMaximize')} aria-label={t('win.maximize')} title={t('win.maximize')}>
                <span>+</span>
              </button>
            </>
          ) : (
            <>
              <i />
              <i />
              <i />
            </>
          )}
        </div>
        <div className="brand">
          <svg width="16" height="16" viewBox="0 0 16 16" aria-hidden="true">
            <path d="M8 0.8 L9.4 6.6 L15.2 8 L9.4 9.4 L8 15.2 L6.6 9.4 L0.8 8 L6.6 6.6 Z" fill="#F0A94A" />
          </svg>
          <b>FineStar</b>
          <span>v{snapshot.version}</span>
        </div>
        <div className="host">
          <i />
          {snapshot.host_name}
        </div>
        {snapshot.model_name && (
          <div className="modelchip">
            <span className="sq" />
            <b>{snapshot.model_name}</b>
          </div>
        )}
        <div className="spacer" />
        <div className={`statusline${running ? ' live' : ''}`}>
          <span className={`led${running ? '' : ' off'}`} />
          <b>{t(titleKey)}</b>
          <span>·</span>
          <span>{snapshot.api_key_required ? t('top.keyRequired') : t('top.nokey')}</span>
        </div>
        <button className="btn ghost" disabled={starting || busy} onClick={running ? stop : start}>
          {powerLabel}
        </button>
        <button className="btn ghost" onClick={toggleLang} aria-label="Language">
          {lang === 'zh' ? 'EN' : '中'}
        </button>
        <button className="btn ghost" onClick={diagnostics}>
          {t('top.diag')}
        </button>
        <DownloadCenter lang={lang} progress={installProgress} active={real === true} appUpdate={appUpdate} onAppUpdate={setAppUpdate} onToast={showToast} />
      </div>

      <div className="body">
        <nav className="rail" aria-label="Main">
          {NAV.map((item, idx) => (
            <button
              key={item}
              className={page === item ? 'on' : ''}
              onClick={() => setPage(item)}
              title={t(`nav.${item}` as I18nKey)}
              data-divider={idx === 6}
            >
              <NavIcon name={item} />
              <span>{t(`nav.${item}` as I18nKey)}</span>
            </button>
          ))}
        </nav>

        <main className="main">
          {real === false && !demo && (
            <div className="banner err" style={{ margin: '10px 14px 0' }}>{t('app.offline')}</div>
          )}
          {real === true && starting && (
            <div className="banner warn" role="status" aria-live="polite" style={{ margin: '10px 14px 0' }}>
              <span className="waitdot" />
              {t('app.starting', { secs: snapshot.start_elapsed_secs ?? 0 })}
            </div>
          )}
          {page === 'overview' && (
            <Overview
              snapshot={snapshot}
              lang={lang}
              demoMode={demo ? demoMode : null}
              onDemoMode={setDemoMode}
              onStart={start}
              onStop={stop}
              onGo={setPage}
              onCopy={copy}
            />
          )}
          {page === 'board' && <Board snapshot={snapshot} lang={lang} demo={demo} onCopy={copy} />}
          {page === 'models' && (
            <Models snapshot={snapshot} lang={lang} demo={demo} onToast={showToast} onSnapshot={setLive} onGo={setPage} />
          )}
          {page === 'remote' && (
            <Remote snapshot={snapshot} lang={lang} demo={demo} onCopy={copy} onToast={showToast} onSnapshot={setLive} />
          )}
          {page === 'connect' && (
            <Connect snapshot={snapshot} lang={lang} demo={demo} onCopy={copy} onToast={showToast} onSnapshot={setLive} />
          )}
          {page === 'activity' && <Activity snapshot={snapshot} lang={lang} demo={demo} onCopy={copy} />}
          {page === 'settings' && (
            <Settings snapshot={snapshot} lang={lang} demo={demo} onLang={changeLang} onToast={showToast} onCopy={copy} onSnapshot={setLive} onStart={start} onStop={stop} onGo={setPage} />
          )}
        </main>
      </div>
      <div className={`toast${toast ? ' on' : ''}`}>{toast}</div>
    </div>
  );
}

function NavIcon({ name }: { name: Page }) {
  if (name === 'overview') {
    return (
      <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
        <circle cx="10" cy="10" r="6.4" />
        <path d="M10 3.6v3M10 13.4v3M3.6 10h3M13.4 10h3" />
      </svg>
    );
  }
  if (name === 'board') {
    return (
      <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
        <path d="M3 16V10M7.6 16V4.5M12.2 16v-4.5M16.8 16V7.5" />
        <path d="M2 17.5h16" />
      </svg>
    );
  }
  if (name === 'models') {
    return (
      <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
        <path d="M10 2.6 17 6.3v7.4L10 17.4 3 13.7V6.3z" />
        <path d="M3 6.3l7 3.8 7-3.8M10 10.1v7.3" />
      </svg>
    );
  }
  if (name === 'remote') {
    return (
      <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
        <circle cx="10" cy="10" r="6.4" />
        <path d="M3.6 10h12.8M10 3.6c2.6 2.1 2.6 10.7 0 12.8M10 3.6c-2.6 2.1-2.6 10.7 0 12.8" />
      </svg>
    );
  }
  if (name === 'connect') {
    return (
      <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
        <path d="M7.5 3.5v3.8M12.5 3.5v3.8M5.2 7.3h9.6v2.2a4.8 4.8 0 0 1-9.6 0z" />
        <path d="M10 14.3v2.2" />
      </svg>
    );
  }
  if (name === 'activity') {
    return (
      <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
        <path d="M2.5 11h3.4L8.4 4.8l3 10.4 2.2-4.2h3.9" />
      </svg>
    );
  }
  return (
    <svg width="18" height="18" viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
      <circle cx="10" cy="10" r="2.9" />
      <path d="M10 2.6v1.9M10 15.5v1.9M2.6 10h1.9M15.5 10h1.9M4.8 4.8l1.3 1.3M13.9 13.9l1.3 1.3M15.2 4.8l-1.3 1.3M6.1 13.9l-1.3 1.3" />
    </svg>
  );
}
