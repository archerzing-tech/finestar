import { useMemo, useState } from 'react';
import { translate, type I18nKey } from './i18n';
import { demoSnapshot, type DemoMode } from './demo';
import Overview from './pages/Overview';
import Placeholder from './pages/Placeholder';
import type { Lang, Page } from './types';

const NAV: Page[] = ['overview', 'board', 'models', 'remote', 'connect', 'activity', 'settings'];

function initialLang(): Lang {
  const stored = localStorage.getItem('finestar.lang');
  if (stored === 'zh' || stored === 'en') return stored;
  return navigator.language.toLowerCase().startsWith('zh') ? 'zh' : 'zh';
}

export default function App() {
  const [page, setPage] = useState<Page>('overview');
  const [lang, setLang] = useState<Lang>(initialLang);
  const [demoMode, setDemoMode] = useState<DemoMode>('running');
  const [toast, setToast] = useState('');
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);

  const snapshot = useMemo(() => demoSnapshot(demoMode), [demoMode]);
  const running = snapshot.state === 'available';

  const showToast = (msg: string) => {
    setToast(msg);
    window.clearTimeout((window as unknown as { __toastT?: number }).__toastT);
    (window as unknown as { __toastT?: number }).__toastT = window.setTimeout(() => setToast(''), 2400);
  };

  const copy = (value: string) => {
    navigator.clipboard?.writeText(value).catch(() => undefined);
    showToast(t('toast.copied', { value }));
  };

  const toggleLang = () => {
    const next: Lang = lang === 'zh' ? 'en' : 'zh';
    setLang(next);
    localStorage.setItem('finestar.lang', next);
  };

  const start = () => {
    setDemoMode('running');
    showToast(t('toast.started'));
  };

  const stop = () => {
    setDemoMode('stopped');
    showToast(t('toast.stopped'));
  };

  const titleKey: I18nKey = running ? 'top.running' : 'top.stopped';
  const powerLabel = running ? t('power.stop') : t('power.start');

  return (
    <div className="app">
      <div className="topbar">
        <div className="lights">
          <i />
          <i />
          <i />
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
        <div className="spacer" />
        <div className="statusline">
          <span className={`led${running ? '' : ' off'}`} />
          <b>{t(titleKey)}</b>
          <span>·</span>
          <span>{snapshot.api_key_required ? t('top.keyRequired') : t('top.nokey')}</span>
          <span>·</span>
          <span style={{ fontFamily: 'var(--mono)', fontSize: 11 }}>{snapshot.local_base_url.split(':')[2]?.split('/')[0]}</span>
        </div>
        <button className="btn ghost" onClick={running ? stop : start}>
          {powerLabel}
        </button>
        <button className="btn ghost" onClick={toggleLang} aria-label="Language">
          {lang === 'zh' ? 'EN' : '中'}
        </button>
        <button className="btn ghost" onClick={() => showToast(lang === 'zh' ? '导出诊断包：日志、版本与配置，已脱敏' : 'Export diagnostics: logs, versions and config, redacted')}>
          {t('top.diag')}
        </button>
      </div>

      <div className="body">
        <nav className="rail" aria-label="Main">
          {NAV.map((item, idx) => (
            <button
              key={item}
              className={page === item || (item === 'settings' && page === 'settings') ? (page === item ? 'on' : '') : ''}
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
          {page === 'overview' ? (
            <Overview
              snapshot={snapshot}
              lang={lang}
              demoMode={demoMode}
              onDemoMode={setDemoMode}
              onStart={start}
              onStop={stop}
              onGo={setPage}
              onCopy={copy}
            />
          ) : (
            <Placeholder title={t(`nav.${page}` as I18nKey)} text={t('placeholder.soon')} />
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
