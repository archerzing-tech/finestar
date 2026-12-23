import { useEffect, useMemo, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchLogs, fetchRequests } from '../api';
import {
  cancelMediaJob,
  fetchMediaJobs,
  fetchMediaSnapshot,
  pauseQueue,
  resumeQueue,
  retryMediaJob,
  type MediaJob,
  type MediaSnapshot,
} from '../mediaApi';
import { demoSnapshot } from '../demo';
import { fmtInt, fmtMs, sourceColor } from '../format';
import CopyButton from '../CopyButton';
import type { Domain, Lang, LogRow, RequestRow, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  domain: Domain;
  demo: boolean;
  onCopy: (value: string) => void;
}

type SourceFilter = 'all' | 'local' | 'tailnet' | 'errors';
type Tab = 'req' | 'task' | 'log';
type T = (key: I18nKey, vars?: Record<string, string | number>) => string;
type KindFilter = 'all' | 'video' | 'image' | 'upscale' | 'swap';
type StreamFilter = 'all' | 'lang' | 'view' | 'switch';

const KIND_KEYS: Record<Exclude<KindFilter, 'all'>, I18nKey> = {
  video: 'act.kind.video',
  image: 'act.kind.image',
  upscale: 'act.kind.upscale',
  swap: 'act.kind.swap',
};

const STATUS_KEYS: Record<string, I18nKey> = {
  queued: 'act.status.queued',
  running: 'act.status.running',
  preparing: 'act.status.preparing',
  finishing: 'act.status.finishing',
  succeeded: 'act.status.succeeded',
  failed: 'act.status.failed',
  canceled: 'act.status.canceled',
  interrupted: 'act.status.interrupted',
};

function jobStatusText(job: MediaJob, t: (key: I18nKey) => string): string {
  if (job.status === 'queued' && job.waiting_reason === 'gpu_llm_busy') return t('act.status.gpuLlmBusy');
  if (job.status === 'queued' && job.waiting_reason === 'gpu_llm_idle') return t('act.status.gpuLlmIdle');
  return STATUS_KEYS[job.status] ? t(STATUS_KEYS[job.status]) : job.status;
}

function jobTone(job: MediaJob): 'ok' | 'warn' | 'err' {
  if (job.status === 'succeeded') return 'ok';
  if (job.status === 'failed' || job.status === 'interrupted') return 'err';
  return 'warn';
}

function jobKind(job: MediaJob): KindFilter {
  const s = `${job.kind} ${job.recipe_json}`.toLowerCase();
  if (s.includes('upscal') || s.includes('relayvsr')) return 'upscale';
  if (s.includes('swap') || s.includes('viggle')) return 'swap';
  if (s.includes('image')) return 'image';
  if (s.includes('video')) return 'video';
  return 'all';
}

function jobProgress(job: MediaJob): number | null {
  if (job.progress !== null && job.progress !== undefined) return Math.round(job.progress * 100);
  try {
    const recipe = JSON.parse(job.recipe_json) as { progress?: number };
    if (typeof recipe.progress === 'number') return Math.round(recipe.progress * 100);
  } catch {}
  return null;
}

function fmtClock(ts: number): string {
  const d = new Date(ts * 1000);
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}:${String(d.getSeconds()).padStart(2, '0')}`;
}

function fmtJobTime(ts: number): string {
  return new Date(ts * 1000).toLocaleString();
}

interface StreamEvent {
  id: string;
  ts: string;
  sortKey: number;
  domain: 'lang' | 'view' | 'switch';
  title: string;
  detail: string;
  tone: 'ok' | 'warn' | 'err';
  job?: MediaJob;
}

export default function Activity({ snapshot, lang, domain, demo, onCopy }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [tab, setTab] = useState<Tab>(() => (domain === 'view' ? 'task' : 'req'));
  const [source, setSource] = useState<SourceFilter>('all');
  const [kind, setKind] = useState<KindFilter>('all');
  const [streamFilter, setStreamFilter] = useState<StreamFilter>('all');
  const [query, setQuery] = useState('');
  const [requests, setRequests] = useState<RequestRow[]>([]);
  const [logs, setLogs] = useState<LogRow[]>([]);
  const [jobs, setJobs] = useState<MediaJob[]>([]);
  const [media, setMedia] = useState<MediaSnapshot | null>(null);
  const [detailJob, setDetailJob] = useState<MediaJob | null>(null);
  const [detailReq, setDetailReq] = useState<RequestRow | null>(null);

  useEffect(() => {
    setTab(domain === 'view' ? 'task' : 'req');
  }, [domain]);

  useEffect(() => {
    if (demo) {
      setRequests(demoRequests());
      setLogs([...demoSnapshot('running').logs]);
      setJobs(demoJobs(t));
      setMedia(null);
      return;
    }
    let alive = true;
    const poll = async () => {
      const [reqs, rows, jobList, snap] = await Promise.all([
        fetchRequests(100),
        fetchLogs(150),
        fetchMediaJobs(),
        fetchMediaSnapshot(),
      ]);
      if (!alive) return;
      setRequests(reqs);
      setLogs(rows);
      setJobs(jobList);
      setMedia(snap);
    };
    poll();
    const timer = window.setInterval(poll, 2500);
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

  const filteredJobs = useMemo(() => {
    const q = query.trim().toLowerCase();
    return jobs.filter((job) => {
      if (kind !== 'all' && jobKind(job) !== kind) return false;
      if (q && !job.id.toLowerCase().includes(q) && !(job.model_id ?? '').toLowerCase().includes(q)) return false;
      return true;
    });
  }, [jobs, kind, query]);

  const events = useMemo<StreamEvent[]>(() => {
    const list: StreamEvent[] = [];
    logs.forEach((l, i) => {
      const text = `${l.event} ${l.message} ${l.component}`.toLowerCase();
      const isSwitch = /让出|接管|卸载|加载|yield|takeover|gpu.*(lease|switch)/i.test(text);
      list.push({
        id: `log-${i}-${l.ts}`,
        ts: l.ts.includes(' ') ? l.ts.split(' ').pop() ?? l.ts : l.ts,
        sortKey: new Date(`${new Date().toISOString().slice(0, 10)}T${l.ts.split(' ').pop() ?? l.ts}`).getTime() || 0,
        domain: isSwitch ? 'switch' : 'lang',
        title: `${l.component} · ${l.event}`,
        detail: l.message,
        tone: l.level === 'ERROR' ? 'err' : l.level === 'WARN' ? 'warn' : 'ok',
      });
    });
    jobs.forEach((job) => {
      const k = jobKind(job);
      list.push({
        id: `job-${job.id}`,
        ts: fmtClock(job.created_at),
        sortKey: job.created_at * 1000,
        domain: 'view',
        title: `${k === 'all' ? t('act.tabTask') : t(KIND_KEYS[k])} · ${job.id}`,
        detail: `${jobStatusText(job, t)}${job.model_id ? ` · ${job.model_id}` : ''} · ${job.source === 'local' ? t('src.local') : job.source}`,
        tone: jobTone(job),
        job,
      });
    });
    return list
      .filter((e) => streamFilter === 'all' || e.domain === streamFilter)
      .filter((e) => !query.trim() || `${e.title} ${e.detail}`.toLowerCase().includes(query.trim().toLowerCase()))
      .sort((a, b) => b.sortKey - a.sortKey);
  }, [logs, jobs, streamFilter, query, t]);

  const refreshJobs = async () => {
    if (demo) return;
    const [jobList, snap] = await Promise.all([fetchMediaJobs(), fetchMediaSnapshot()]);
    setJobs(jobList);
    setMedia(snap);
  };

  const toggleQueue = async () => {
    if (demo) return;
    if (media?.queue_paused) await resumeQueue();
    else await pauseQueue();
    await refreshJobs();
  };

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
        <div className="tabs" role="tablist">
          <button type="button" role="tab" aria-selected={tab === 'req'} className={tab === 'req' ? 'on' : ''} onClick={() => setTab('req')}>
            {t('act.tabReq')}
          </button>
          <button type="button" role="tab" aria-selected={tab === 'task'} className={tab === 'task' ? 'on' : ''} onClick={() => setTab('task')}>
            {t('act.tabTask')}
          </button>
          <button type="button" role="tab" aria-selected={tab === 'log'} className={tab === 'log' ? 'on' : ''} onClick={() => setTab('log')}>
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
                        <td colSpan={8} className="emptycell">
                          {t('act.empty')}
                        </td>
                      </tr>
                    ) : (
                      filteredRequests.map((r) => (
                        <tr
                          key={r.request_id}
                          className={`req-row${detailReq?.request_id === r.request_id ? ' on' : ''}`}
                          tabIndex={0}
                          aria-label={t('act.detailOpen')}
                          onClick={() => setDetailReq(detailReq?.request_id === r.request_id ? null : r)}
                          onKeyDown={(e) => {
                            if (e.key === 'Enter' || e.key === ' ') {
                              e.preventDefault();
                              setDetailReq(detailReq?.request_id === r.request_id ? null : r);
                            }
                          }}
                        >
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
              {detailReq && (
                <div className="req-detail">
                  <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 6 }}>
                    <b style={{ fontSize: 'var(--fs-sm)' }}>{t('act.detailTitle')} · {detailReq.at}</b>
                    <div style={{ display: 'flex', gap: 6 }}>
                      <button
                        className="btn ghost xs"
                        onClick={() => onCopy(detailReq.request_id)}
                      >
                        {t('act.detailCopy')}
                      </button>
                      <button
                        className="btn ghost xs"
                        onClick={() => setDetailReq(null)}
                      >
                        {t('act.detailClose')}
                      </button>
                    </div>
                  </div>
                  <div className="grid2">
                    <div className="kv2"><span>{t('act.detailTime')}</span><span>{detailReq.at}</span></div>
                    <div className="kv2"><span>{t('act.detailSource')}</span><span>{sourceLabel(detailReq.source)}</span></div>
                    <div className="kv2"><span>{t('act.detailEndpoint')}</span><span>{detailReq.endpoint}</span></div>
                    <div className="kv2"><span>{t('act.detailStatus')}</span><span>{detailReq.status}</span></div>
                    <div className="kv2"><span>{t('act.detailDur')}</span><span>{fmtMs(detailReq.duration_ms)}</span></div>
                    <div className="kv2"><span>{t('act.detailTtft')}</span><span>{fmtMs(detailReq.ttft_ms)}</span></div>
                    <div className="kv2">
                      <span>{t('act.detailTokens')}</span>
                      <span>
                        {detailReq.prompt_tokens !== null ? fmtInt(detailReq.prompt_tokens) : '—'} / {detailReq.completion_tokens !== null ? fmtInt(detailReq.completion_tokens) : '—'}
                      </span>
                    </div>
                    <div className="kv2">
                      <span>{t('act.detailTokenSrc')}</span>
                      <span>{detailReq.prompt_tokens === null && detailReq.completion_tokens === null ? '—' : detailReq.estimated ? t('act.detailTokenEst') : t('act.detailTokenUpstream')}</span>
                    </div>
                    <div className="kv2"><span>{t('act.detailId')}</span><span>{detailReq.request_id}</span></div>
                  </div>
                  <div className="note" style={{ margin: '8px 0 0', paddingTop: 6 }}>{t('act.detailNote')}</div>
                </div>
              )}
            </div>
          </div>
        ) : tab === 'task' ? (
          <div style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
            <div className="panel" style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
              <div className="ph">
                <h2>{t('act.tabTask')}</h2>
                <span className="en">MEDIA JOBS</span>
                <div className="r">
                  <span className="small muted">
                    {t('act.status.running')} {media?.counts.running ?? jobs.filter((j) => j.status === 'running').length} · {t('act.status.queued')} {media?.counts.queued ?? jobs.filter((j) => j.status === 'queued').length}
                  </span>
                  <button className="btn ghost xs" onClick={toggleQueue}>
                    {media?.queue_paused ? t('act.job.resume') : t('act.job.pause')}
                  </button>
                  <button className="btn ghost xs" onClick={refreshJobs}>
                    {t('act.job.refresh')}
                  </button>
                </div>
              </div>
              <div className="filters">
                <button className={`chip${kind === 'all' ? ' on' : ''}`} onClick={() => setKind('all')}>
                  {t('act.job.allKinds')}
                </button>
                {(Object.keys(KIND_KEYS) as Exclude<KindFilter, 'all'>[]).map((k) => (
                  <button key={k} className={`chip${kind === k ? ' on' : ''}`} onClick={() => setKind(k)}>
                    {t(KIND_KEYS[k])}
                  </button>
                ))}
                <div className="search">
                  <span>⌕</span>
                  <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('act.searchReq')} />
                </div>
              </div>
              <div className="tablewrap">
                <table className="table">
                  <thead>
                    <tr>
                      <th>{t('act.jobCol.id')}</th>
                      <th style={{ width: 78 }}>{t('act.jobCol.kind')}</th>
                      <th style={{ width: 210 }}>{t('act.jobCol.status')}</th>
                      <th style={{ width: 100 }}>{t('act.jobCol.progress')}</th>
                      <th style={{ width: 78 }}>{t('act.jobCol.source')}</th>
                      <th style={{ width: 160 }}>{t('act.jobCol.created')}</th>
                      <th style={{ width: 164 }}>{t('act.jobCol.actions')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {filteredJobs.length === 0 ? (
                      <tr>
                        <td colSpan={7} className="emptycell">
                          {t('act.empty')}
                        </td>
                      </tr>
                    ) : (
                      filteredJobs.map((job) => {
                        const pct = jobProgress(job);
                        return (
                          <tr key={job.id}>
                            <td className="n">{job.id}</td>
                            <td>{jobKind(job) === 'all' ? job.kind : t(KIND_KEYS[jobKind(job) as Exclude<KindFilter, 'all'>])}</td>
                            <td>
                              <span className={`row-status ${jobTone(job)}`}>
                                <i />
                                {jobStatusText(job, t)}
                              </span>
                            </td>
                            <td className="n">{pct !== null ? `${pct}%` : '—'}</td>
                            <td className="n">{job.source === 'local' ? t('src.local') : job.source}</td>
                            <td className="n">{fmtJobTime(job.created_at)}</td>
                            <td>
                              <div style={{ display: 'flex', gap: 6, flexWrap: 'wrap' }}>
                                {['queued', 'running', 'preparing', 'finishing'].includes(job.status) && (
                                  <button className="btn ghost xs" onClick={() => cancelMediaJob(job.id).then(refreshJobs)}>
                                    {t('act.job.cancel')}
                                  </button>
                                )}
                                {['failed', 'canceled', 'interrupted'].includes(job.status) && (
                                  <button className="btn ghost xs" onClick={() => retryMediaJob(job.id).then(refreshJobs)}>
                                    {t('act.job.retry')}
                                  </button>
                                )}
                                <button
                                  className="btn ghost xs"
                                  onClick={() => setDetailJob(detailJob?.id === job.id ? null : job)}
                                >
                                  {t('act.job.detail')}
                                </button>
                              </div>
                            </td>
                          </tr>
                        );
                      })
                    )}
                  </tbody>
                </table>
              </div>
              <div className="listfoot">
                <span>{t('act.job.foot')}</span>
                <span style={{ marginLeft: 'auto', fontFamily: 'var(--mono)' }}>GET /v1/media/jobs</span>
              </div>
            </div>
          </div>
        ) : (
          <div style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
            <div className="panel" style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
              <div className="ph">
                <h2>{t('act.stream.title')}</h2>
                <span className="en">EVENTS</span>
                <div className="r">{t('act.stream.note')}</div>
              </div>
              <div className="filters">
                {(['all', 'lang', 'view', 'switch'] as StreamFilter[]).map((f) => (
                  <button key={f} className={`chip${streamFilter === f ? ' on' : ''}`} onClick={() => setStreamFilter(f)}>
                    {f === 'all' ? t('act.stream.all') : t(`act.stream.${f}` as I18nKey)}
                  </button>
                ))}
                <div className="search">
                  <span>⌕</span>
                  <input value={query} onChange={(e) => setQuery(e.target.value)} placeholder={t('act.searchLog')} />
                </div>
              </div>
              <div className="tablewrap" style={{ flex: 1 }}>
                {events.length === 0 ? (
                  <div className="emptycell">{t('act.empty')}</div>
                ) : (
                  events.map((e) => (
                    <div className="mk-ev" key={e.id}>
                      <span className="time">{e.ts}</span>
                      <div className="body">
                        <div className="line1">
                          <span className={`pill ${e.domain === 'lang' ? 'lang' : e.domain === 'view' ? 'view' : 'off'}`}>
                            {t(`act.stream.${e.domain}` as I18nKey)}
                          </span>
                          <b>{e.title}</b>
                          <span className={`row-status ${e.tone}`}>
                            <i />
                            {e.tone === 'ok' ? 'OK' : e.tone === 'warn' ? 'WARN' : 'ERR'}
                          </span>
                        </div>
                        <div className="line2">{e.detail}</div>
                      </div>
                      {e.job && (
                        <div className="act">
                          {['queued', 'preparing', 'running', 'finishing'].includes(e.job.status) && (
                            <button className="btn ghost xs" onClick={() => cancelMediaJob(e.job!.id).then(refreshJobs)}>
                              {t('act.job.cancel')}
                            </button>
                          )}
                          {['failed', 'canceled', 'interrupted'].includes(e.job.status) && (
                            <button className="btn ghost xs" onClick={() => retryMediaJob(e.job!.id).then(refreshJobs)}>
                              {t('act.job.retry')}
                            </button>
                          )}
                          <button className="btn ghost xs" onClick={() => setDetailJob(e.job!)}>
                            {t('act.job.detail')}
                          </button>
                        </div>
                      )}
                    </div>
                  ))
                )}
              </div>
              <div className="listfoot">
                <span>{t('act.stream.foot')}</span>
                <span style={{ marginLeft: 'auto', fontFamily: 'var(--mono)' }}>GET /v1/logs</span>
              </div>
            </div>
          </div>
        )}
        {detailJob && (
          <div className="panel" style={{ gridColumn: 'span 12' }}>
            <div className="jobdetail" style={{ borderTop: 0 }}>
              <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', marginBottom: 6 }}>
                <b style={{ fontSize: 'var(--fs-sm)' }}>{detailJob.id}</b>
                <button className="btn ghost xs" onClick={() => setDetailJob(null)}>
                  {t('act.job.close')}
                </button>
              </div>
              {detailJob.error_code && (
                <div className="small" style={{ color: 'var(--err)', marginBottom: 6 }}>
                  {detailJob.error_code}: {detailJob.error_detail}
                </div>
              )}
              <pre style={{ fontSize: 'var(--fs-xs)', color: 'var(--ink-2)', whiteSpace: 'pre-wrap', wordBreak: 'break-all', margin: 0 }}>
                {detailJob.argv_json ?? detailJob.recipe_json}
              </pre>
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

function demoJobs(t: T): MediaJob[] {
  const now = Math.floor(Date.now() / 1000);
  return [
    { id: 'job_8f2a', kind: 'video', status: 'queued', waiting_reason: 'gpu_llm_busy', recipe_json: '{"kind":"video","prompt":"a cat walking"}', argv_json: null, engine_version: '0.5.25', model_id: 'wan2.2-i2v', seed: 42, progress: null, phase: null, exit_code: null, error_code: null, error_detail: null, output_path: null, priority: 1, source: 'local', created_at: now - 120, started_at: null, finished_at: null, elapsed_ms: null },
    { id: 'job_8f19', kind: 'image', status: 'queued', waiting_reason: 'job_8f2a', recipe_json: '{"kind":"image","prompt":"a quiet harbor"}', argv_json: null, engine_version: '0.5.25', model_id: 'flux-schnell', seed: 7, progress: null, phase: null, exit_code: null, error_code: null, error_detail: null, output_path: null, priority: 1, source: 'local', created_at: now - 260, started_at: null, finished_at: null, elapsed_ms: null },
    { id: 'job_8ef0', kind: 'video', status: 'failed', waiting_reason: null, recipe_json: '{"kind":"video","prompt":"city rain"}', argv_json: null, engine_version: '0.5.25', model_id: 'wan2.2-i2v', seed: 12, progress: null, phase: null, exit_code: 2, error_code: 'CUDA OOM', error_detail: t('vboard.demoOom'), output_path: null, priority: 1, source: 'local', created_at: now - 900, started_at: now - 880, finished_at: now - 820, elapsed_ms: 60000 },
    { id: 'job_8e77', kind: 'image', status: 'succeeded', waiting_reason: null, recipe_json: '{"kind":"image","prompt":"mountain dusk"}', argv_json: null, engine_version: '0.5.25', model_id: 'flux-schnell', seed: 3, progress: 1, phase: null, exit_code: 0, error_code: null, error_detail: null, output_path: '/outputs/job_8e77.png', priority: 1, source: 'tailnet', created_at: now - 1800, started_at: now - 1790, finished_at: now - 1784, elapsed_ms: 6400 },
  ];
}
