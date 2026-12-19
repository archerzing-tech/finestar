import { useEffect, useMemo, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchLogs, fetchRequests } from '../api';
import { demoSnapshot } from '../demo';
import { fmtInt, fmtMs, sourceColor } from '../format';
import CopyButton from '../CopyButton';
import type { Lang, LogRow, RequestRow, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  demo: boolean;
  onCopy: (value: string) => void;
}

type SourceFilter = 'all' | 'local' | 'tailnet' | 'errors';

export default function Activity({ snapshot, lang, demo, onCopy }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [tab, setTab] = useState<'req' | 'log'>('req');
  const [source, setSource] = useState<SourceFilter>('all');
  const [query, setQuery] = useState('');
  const [requests, setRequests] = useState<RequestRow[]>([]);
  const [logs, setLogs] = useState<LogRow[]>([]);

  useEffect(() => {
    if (demo) {
      setRequests(demoRequests());
      setLogs([...demoSnapshot('running').logs]);
      return;
    }
    let alive = true;
    const load = async () => {
      const [reqs, rows] = await Promise.all([fetchRequests(100), fetchLogs(150)]);
      if (!alive) return;
      setRequests(reqs);
      setLogs(rows);
    };
    load();
    const timer = window.setInterval(load, 2500);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [demo]);

  const sourceLabel = (s: string) => t(s === 'local' ? 'src.local' : s === 'tailnet' ? 'src.tailnet' : 'src.public');

  const filteredRequests = useMemo(() => {
    const q = query.trim().toLowerCase();
    return requests.filter((r) => {
      if (source === 'local' && r.source !== 'local') return false;
      if (source === 'tailnet' && r.source !== 'tailnet') return false;
      if (source === 'errors' && r.status < 400) return false;
      if (q && !r.request_id.toLowerCase().includes(q) && !r.endpoint.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [requests, source, query]);

  const filteredLogs = useMemo(() => {
    const q = query.trim().toLowerCase();
    return logs.filter((l) => {
      if (source === 'errors' && l.level !== 'ERROR' && l.level !== 'WARN') return false;
      if (source === 'local' && l.component !== 'app') return false;
      if (source === 'tailnet' && l.component !== 'tailscale') return false;
      if (q && !l.event.toLowerCase().includes(q) && !l.message.toLowerCase().includes(q) && !l.component.toLowerCase().includes(q)) return false;
      return true;
    });
  }, [logs, source, query]);

  const copyDiag = () => {
    const text = [
      `FineStar ${snapshot.version} ${snapshot.host_name} ${snapshot.platform}`,
      `state=${snapshot.state} model=${snapshot.model_name} local=${snapshot.local_base_url} remote=${snapshot.remote_base_url ?? 'off'}`,
      `api_key=${snapshot.api_key_required ? 'required' : 'off'} error=${snapshot.error ?? 'none'}`,
      '',
      ...logs.slice(0, 40).map((l) => `${l.ts} ${l.level} ${l.component} ${l.event} ${l.message}`),
    ].join('\n');
    onCopy(text);
  };

  const isErrRow = (r: RequestRow) => r.status >= 400;

  return (
    <section className="screen" id="screen-activity">
      <div className="pagehead">
        <h1>{t('act.title')}</h1>
        <span className="tag">LOG · 01</span>
        <span className="sub">{t('act.sub')}</span>
        <div className="right">
          <CopyButton lang={lang} labelKey="act.copyDiag" onClick={copyDiag} />
        </div>
      </div>
      <div className="pagescroll">
      <div className="tabs">
        <button className={tab === 'req' ? 'on' : ''} onClick={() => setTab('req')}>
          {t('act.tabReq')}
        </button>
        <button className={tab === 'log' ? 'on' : ''} onClick={() => setTab('log')}>
          {t('act.tabLog')}
        </button>
      </div>

      {tab === 'req' ? (
        <div style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
          <div className="filters">
            <button className={`chip${source === 'all' ? ' on' : ''}`} onClick={() => setSource('all')}>
              {t('act.filterAll')}
            </button>
            <button className={`chip${source === 'local' ? ' on' : ''}`} onClick={() => setSource('local')}>
              {t('act.filterLocal')}
            </button>
            <button className={`chip${source === 'tailnet' ? ' on' : ''}`} onClick={() => setSource('tailnet')}>
              {t('act.filterTailnet')}
            </button>
            <button className={`chip${source === 'errors' ? ' on' : ''}`} onClick={() => setSource('errors')}>
              {t('act.filterErrors')}
            </button>
            <div className="search">
              <span>⌕</span>
              <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('act.searchReq')} />
            </div>
          </div>
          <div className="panel" style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
            <div className="tablewrap">
              <table className="table">
                <thead>
                  <tr>
                    <th>{t('act.col.time')}</th>
                    <th>{t('act.col.src')}</th>
                    <th>{t('act.col.endpoint')}</th>
                    <th>{t('act.col.status')}</th>
                    <th>{t('act.col.dur')}</th>
                    <th>{t('act.col.ttft')}</th>
                    <th>{t('act.col.tokens')}</th>
                    <th>{t('act.col.id')}</th>
                  </tr>
                </thead>
                <tbody>
                  {filteredRequests.length === 0 ? (
                    <tr>
                      <td colSpan={8} style={{ textAlign: 'center', padding: 24, color: 'var(--ink-3)' }}>
                        {t('act.empty')}
                      </td>
                    </tr>
                  ) : (
                    filteredRequests.map((r) => (
                      <tr key={r.request_id}>
                        <td className="n">{r.at}</td>
                        <td>
                          <span className="src">
                            <i style={{ background: sourceColor(r.source) }} />
                            {sourceLabel(r.source)}
                          </span>
                        </td>
                        <td className="n">{r.endpoint}</td>
                        <td>
                          <span className={`code${isErrRow(r) ? ' e' : ''}`}>{r.status}</span>
                        </td>
                        <td className="n">{fmtMs(r.duration_ms)}</td>
                        <td className="n">{fmtMs(r.ttft_ms)}</td>
                        <td className="n">
                          {r.prompt_tokens !== null ? fmtInt(r.prompt_tokens) : '—'} / {r.completion_tokens !== null ? fmtInt(r.completion_tokens) : '—'}
                          {r.estimated ? <span className="muted small"> · {t('live.estimated')}</span> : null}
                        </td>
                        <td className="n">{r.request_id}</td>
                      </tr>
                    ))
                  )}
                </tbody>
              </table>
            </div>
            <div className="listfoot">
              <span>{t('act.reqFoot', { shown: filteredRequests.length, total: requests.length })}</span>
              <span>·</span>
              <span>{t('act.retention')}</span>
              <span style={{ marginLeft: 'auto' }}>{t('act.idNote')}</span>
            </div>
          </div>
        </div>
      ) : (
        <div style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
          <div className="filters">
            <button className={`chip${source === 'all' ? ' on' : ''}`} onClick={() => setSource('all')}>
              {t('act.filterAll')}
            </button>
            <button className={`chip${source === 'errors' ? ' on' : ''}`} onClick={() => setSource('errors')}>
              {t('act.filterErrors')}
            </button>
            <div className="search">
              <span>⌕</span>
              <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('act.searchLog')} />
            </div>
          </div>
          <div className="panel logwrap" style={{ flex: 1, minHeight: 0, overflow: 'auto' }}>
            {filteredLogs.length === 0 ? (
              <div style={{ padding: 24, textAlign: 'center', color: 'var(--ink-3)' }}>{t('act.empty')}</div>
            ) : (
              filteredLogs.map((l, i) => (
                <div className="logrow" key={`${l.ts}-${l.event}-${i}`}>
                  <span className="t">{l.ts}</span>
                  <span className={`lv ${l.level === 'ERROR' ? 'e' : l.level === 'WARN' ? 'w' : 'i'}`}>{l.level}</span>
                  <span className="c">{l.component}</span>
                  <span className="ev">{l.event}</span>
                  <span className="msg">{l.message}</span>
                </div>
              ))
            )}
          </div>
          <div className="small muted" style={{ marginTop: 8 }}>
            {t('act.logFoot')}
          </div>
        </div>
      )}
      </div>
    </section>
  );
}

function demoRequests(): RequestRow[] {
  return [
    { at: '14:32:05', source: 'local', endpoint: '/v1/chat/completions', status: 200, duration_ms: 2100, ttft_ms: 780, prompt_tokens: 1200, completion_tokens: 860, estimated: false, request_id: '9f2c4a17' },
    { at: '14:31:58', source: 'tailnet', endpoint: '/v1/chat/completions', status: 502, duration_ms: 8400, ttft_ms: 1100, prompt_tokens: 3800, completion_tokens: 2400, estimated: true, request_id: '3a1d88b0' },
    { at: '14:31:40', source: 'local', endpoint: '/v1/messages', status: 200, duration_ms: 5200, ttft_ms: 900, prompt_tokens: 2100, completion_tokens: 1100, estimated: false, request_id: '7c05e2f1' },
    { at: '14:30:57', source: 'local', endpoint: '/v1/models', status: 200, duration_ms: 12, ttft_ms: null, prompt_tokens: null, completion_tokens: null, estimated: false, request_id: 'b41e0092' },
  ];
}
