import { useEffect, useMemo, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchStats } from '../api';
import { demoStats } from '../demo';
import { fmtCompact, fmtInt, fmtMs, niceMax, sourceColor } from '../format';
import type { Domain, Lang, ServiceSnapshot, StatsTotals } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  domain: Domain;
  demo: boolean;
  onCopy: (value: string) => void;
}

type Range = 'today' | '24h' | '7d' | '30d';
const RANGES: { id: Range; key: I18nKey }[] = [
  { id: 'today', key: 'board.rangeToday' },
  { id: '24h', key: 'board.range24h' },
  { id: '7d', key: 'board.range7d' },
  { id: '30d', key: 'board.range30d' },
];

function emptyStats(range: Range): StatsTotals {
  return {
    requests: 0,
    success: 0,
    errors: 0,
    prompt_tokens: 0,
    completion_tokens: 0,
    estimated_ratio: null,
    sessions: 0,
    decode_tps: null,
    ttft_p50_ms: null,
    ttft_p95_ms: null,
    availability: null,
    local_requests: 0,
    tailnet_requests: 0,
    public_requests: 0,
    hourly: [],
    endpoints: [],
    top_errors: [],
    health: [],
    range,
    generated_at: '—',
  };
}

function Scale({ pct, color }: { pct: number; color?: 'remote' }) {
  const clamped = Math.max(0, Math.min(100, pct));
  return (
    <div className="scale">
      <div className="base" />
      <div className={`fill${color === 'remote' ? ' r' : ''}`} style={{ width: `${clamped}%` }} />
      {Array.from({ length: 25 }, (_, i) => (
        <div key={i} className={i % 6 === 0 ? 't m' : 't'} style={{ left: `${(i / 24) * 100}%` }} />
      ))}
      <div className="cur" style={{ left: `${clamped}%`, borderBottomColor: color === 'remote' ? 'var(--remote)' : undefined }} />
    </div>
  );
}

function MiniDial({ value, pct, label, color }: { value: string; pct: number; label: string; color: string }) {
  const r = 34;
  const c = 2 * Math.PI * r;
  const clamped = Math.max(0, Math.min(1, pct));
  return (
    <div className="dial">
      <svg width="86" height="52" viewBox="0 0 86 52" aria-hidden="true">
        <path d="M9 44a34 34 0 0 1 68 0" fill="none" stroke="#2A2D30" strokeWidth="6" />
        <path
          d="M9 44a34 34 0 0 1 68 0"
          fill="none"
          stroke={color}
          strokeWidth="6"
          strokeDasharray={`${(clamped * c) / 2} ${c}`}
        />
        <line x1="43" y1="44" x2="43" y2="14" stroke="#EDE8DE" strokeWidth="1.6" transform={`rotate(${-90 + clamped * 180} 43 44)`} />
        <circle cx="43" cy="44" r="2.4" fill="#EDE8DE" />
      </svg>
      <div className="n">{value}</div>
      <div className="k">{label}</div>
    </div>
  );
}

export default function Board({ snapshot, lang, demo, onCopy }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [range, setRange] = useState<Range>('today');
  const [stats, setStats] = useState<StatsTotals | null>(null);

  useEffect(() => {
    if (demo) {
      setStats(demoStats(range));
      return;
    }
    let alive = true;
    const load = async () => {
      const s = await fetchStats(range);
      if (alive && s) setStats(s);
    };
    load();
    const timer = window.setInterval(load, 4000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [range, demo]);

  const data = stats ?? (demo ? demoStats(range) : emptyStats(range));
  const totals = {
    req: data.requests,
    tokIn: data.prompt_tokens,
    tokOut: data.completion_tokens,
    tok: data.prompt_tokens + data.completion_tokens,
    sessions: data.sessions,
    tps: data.decode_tps,
    p50: data.ttft_p50_ms,
    p95: data.ttft_p95_ms,
    up: data.availability,
  };

  const maxReq = niceMax(Math.max(data.requests, 4));
  const maxTok = niceMax(Math.max(totals.tok, 1000));
  const maxSes = niceMax(Math.max(totals.sessions, 4));
  const p95Sec = totals.p95 !== null ? totals.p95 / 1000 : null;
  const ttftText = p95Sec === null ? '—' : p95Sec >= 1 ? p95Sec.toFixed(1) : String(Math.round(totals.p95 ?? 0));
  const ttftUnit = p95Sec === null ? '' : p95Sec >= 1 ? t('board.kpi.p95') : 'ms P95';

  const bars = useMemo(() => {
    const rows = data.hourly.length > 0 ? data.hourly : [];
    const max = niceMax(Math.max(1, ...rows.map((b) => b.local + b.tailnet + b.public)));
    return { rows, max };
  }, [data]);

  const peak = useMemo(() => {
    if (bars.rows.length === 0) return null;
    let best = bars.rows[0];
    for (const b of bars.rows) {
      if (b.local + b.tailnet + b.public > best.local + best.tailnet + best.public) best = b;
    }
    return { value: best.local + best.tailnet + best.public, label: best.hour };
  }, [bars]);

  const sourceTotal = data.local_requests + data.tailnet_requests + data.public_requests;
  const pctOf = (n: number) => (sourceTotal > 0 ? Math.round((n / sourceTotal) * 100) : 0);
  const endTotal = data.endpoints.reduce((a, b) => a + b.count, 0);
  const live = snapshot.live;
  const healthOk = data.health.filter((h) => h.ok === true).length;
  const healthKnown = data.health.length;

  const exportJson = () => {
    onCopy(JSON.stringify(data, null, 2).slice(0, 1800));
  };

  const endLabel = (ep: string) => {
    const last = ep.split('/').filter(Boolean).pop() ?? ep;
    const map: Record<string, string> = {
      'chat/completions': 'Chat',
      messages: 'Messages',
      responses: 'Responses',
      models: 'Models',
    };
    return map[last] ?? last;
  };

  return (
    <section className="screen" id="screen-board">
      <div className="pagehead">
        <h1>{t('board.title')}</h1>
        <span className="tag">{t('board.tag')}</span>
        <span className="sub">
          {snapshot.host_name} · {snapshot.platform} · {data.generated_at}
        </span>
        <div className="right">
          <div className="seg">
            {RANGES.map((r) => (
              <button key={r.id} className={range === r.id ? 'on' : ''} onClick={() => setRange(r.id)}>
                {t(r.key)}
              </button>
            ))}
          </div>
          <button className="btn ghost" onClick={exportJson}>
            {t('board.export')}
          </button>
        </div>
      </div>

      <div className="pagescroll">
      <div className="grid">
        <div className="panel kpi">
          <div className="l">
            <span className="ix">01</span>
            {t('board.kpi.req')} <em>REQ</em>
          </div>
          <div className="v">
            {fmtInt(totals.req)}
            <span>{t('board.kpi.times')}</span>
          </div>
          <Scale pct={(totals.req / maxReq) * 100} />
          <div className="range">
            <span>{t('board.kpi.rangeLow')}</span>
            <span>{fmtInt(maxReq)}</span>
          </div>
          <div className="sub">
            {t('board.kpi.success', { n: fmtInt(data.success) })} · {t('board.kpi.fail', { n: fmtInt(data.errors) })}
          </div>
        </div>

        <div className="panel kpi">
          <div className="l">
            <span className="ix">02</span>
            {t('board.kpi.tok')} <em>TOK</em>
          </div>
          <div className="v">
            {fmtCompact(totals.tok)}
            {data.estimated_ratio !== null && (
              <span className="est">{t('board.kpi.estRatio', { pct: Math.round(data.estimated_ratio * 100) })}</span>
            )}
          </div>
          <Scale pct={(totals.tok / maxTok) * 100} color="remote" />
          <div className="range">
            <span>{t('board.kpi.rangeLow')}</span>
            <span>{fmtCompact(maxTok)}</span>
          </div>
          <div className="sub">
            {t('board.kpi.in', { v: fmtCompact(totals.tokIn) })} · {t('board.kpi.out', { v: fmtCompact(totals.tokOut) })}
          </div>
        </div>

        <div className="panel kpi">
          <div className="l">
            <span className="ix">03</span>
            {t('board.kpi.ses')} <em>SES</em>
          </div>
          <div className="v">{fmtInt(totals.sessions)}</div>
          <Scale pct={(totals.sessions / maxSes) * 100} color="remote" />
          <div className="range">
            <span>{t('board.kpi.rangeLow')}</span>
            <span>{fmtInt(maxSes)}</span>
          </div>
          <div className="sub">{t('board.kpi.sessionsHint')}</div>
        </div>

        <div className="panel kpi">
          <div className="l">
            <span className="ix">04</span>
            {t('board.kpi.dec')} <em>DEC</em>
          </div>
          <div className="v">
            {totals.tps !== null ? totals.tps.toFixed(1) : '—'}
            <span>{t('board.kpi.rateUnit')}</span>
          </div>
          <Scale pct={totals.tps !== null ? (totals.tps / 60) * 100 : 0} />
          <div className="range">
            <span>0</span>
            <span>60 tok/s</span>
          </div>
          <div className="sub">{t('board.kpi.decodeHint')}</div>
        </div>

        <div className="panel kpi">
          <div className="l">
            <span className="ix">05</span>
            {t('board.kpi.ttft')} <em>TTFT</em>
          </div>
          <div className="v">
            {ttftText}
            <span>{ttftUnit}</span>
          </div>
          <Scale pct={p95Sec !== null ? Math.min(100, (p95Sec / 2) * 100) : 0} />
          <div className="range">
            <span>0</span>
            <span>2.0s · {t('board.kpi.ttftHint')}</span>
          </div>
          <div className="sub">{t('board.kpi.p50', { v: fmtMs(totals.p50) })}</div>
        </div>

        <div className="panel kpi">
          <div className="l">
            <span className="ix">06</span>
            {t('board.kpi.up')} <em>UP</em>
          </div>
          <div className="v">
            {totals.up !== null ? (totals.up * 100).toFixed(1) : '—'}
            <span>%</span>
          </div>
          <Scale pct={totals.up !== null ? totals.up * 100 : 0} color="remote" />
          <div className="range">
            <span>0</span>
            <span>100%</span>
          </div>
          <div className="sub">{t('board.kpi.upHint')}</div>
        </div>

        <div className="panel chart">
          <div className="ph">
            <h2>{t('board.chart.title')}</h2>
            <span className="en">REQ / HOUR</span>
            <div className="r">
              {peak && peak.value > 0 && <span style={{ fontFamily: 'var(--mono)', fontSize: 10, color: '#C99553' }}>{t('board.chart.peak', { v: peak.value, t: peak.label })}</span>}
              <span className="legend">
                <span>
                  <i style={{ background: 'var(--local)' }} />
                  {t('board.chart.local')}
                  <b>{fmtInt(data.local_requests)}</b>
                </span>
                <span>
                  <i style={{ background: 'var(--remote)' }} />
                  {t('board.chart.tailnet')}
                  <b>{fmtInt(data.tailnet_requests)}</b>
                </span>
              </span>
            </div>
          </div>
          <div className="pb">
            <div className="live">
              <span className="livedot" />
              <span className="lk">LIVE</span>
              <span className="k">{t('board.liveRow.decode')}</span>
              <span className="v">{live?.decode_tps !== null && live?.decode_tps !== undefined ? live.decode_tps.toFixed(1) : '—'}</span>
              <span className="u">tok/s</span>
              <span className="sp" />
              <span className="k">{t('board.liveRow.req')}</span>
              <span className="reqv">{live?.request_rate !== null && live?.request_rate !== undefined ? live.request_rate.toFixed(2) : '—'}</span>
              <span className="u">/s</span>
              <span className="k">{t('board.liveRow.slots')}</span>
              <span className="v">{live?.slots_in_use ?? '—'}</span>
              <span className="u">/ {live?.slots_max ?? '—'}</span>
              <span className="k">{t('board.liveRow.queue')}</span>
              <span className="v">{live?.queue_length ?? '—'}</span>
            </div>
            <div className="plot">
              {Array.from({ length: 5 }, (_, g) => (
                <div key={g} className={g === 0 || g === 4 ? 'gl major' : 'gl'} style={{ top: `${g * 25}%` }}>
                  <span className="ylab">{g === 4 ? fmtInt(bars.max) : g === 0 ? '0' : Math.round(((4 - g) * bars.max) / 4)}</span>
                </div>
              ))}
              <div className="bars">
                {bars.rows.length === 0 ? (
                  <div className="muted small" style={{ margin: 'auto' }}>
                    {t('board.chart.empty')}
                  </div>
                ) : (
                  bars.rows.map((b, i) => {
                    const total = b.local + b.tailnet + b.public;
                    const h = (total / bars.max) * 100;
                    const seg = (n: number) => (total > 0 ? `${(n / total) * 100}%` : '0%');
                    return (
                      <div className="bar" key={`${b.hour}-${i}`} title={`${b.hour} · ${total}`}>
                        <div style={{ height: `${h}%`, display: 'flex', flexDirection: 'column', width: '100%' }}>
                          {b.public > 0 && <div style={{ height: seg(b.public), background: 'var(--warn)', opacity: 0.85 }} />}
                          {b.tailnet > 0 && <div style={{ height: seg(b.tailnet), background: 'var(--remote)', opacity: 0.85 }} />}
                          {b.local > 0 && <div style={{ height: seg(b.local), background: 'var(--local)', opacity: 0.9 }} />}
                        </div>
                      </div>
                    );
                  })
                )}
              </div>
            </div>
            <div className="xlab">
              <span>{bars.rows[0]?.hour ?? ''}</span>
              <span>{bars.rows[Math.floor(bars.rows.length / 2)]?.hour ?? ''}</span>
              <span>{bars.rows[bars.rows.length - 1]?.hour ?? ''}</span>
            </div>
          </div>
        </div>

        <div className="panel health">
          <div className="ph">
            <h2>{t('board.health.title')}</h2>
            <span className="en">
              {healthKnown > 0 ? t('board.health.summary', { ok: healthOk, total: healthKnown }) : t('board.health.unknown')}
            </span>
            <div className="r">{t('board.health.sample')}</div>
          </div>
          {data.health.length === 0 ? (
            <div className="row">
              <span className="led" style={{ background: '#3A3D40', boxShadow: 'none' }} />
              <span className="name">{t('board.health.gateway')}</span>
              <span className="msg">{t('board.health.unknown')}</span>
            </div>
          ) : (
            data.health.map((h) => (
              <div className="row" key={h.name}>
                <span
                  className="led"
                  style={
                    h.ok === true
                      ? undefined
                      : h.ok === false
                        ? { background: 'var(--err)', boxShadow: 'none' }
                        : { background: '#3A3D40', boxShadow: 'none' }
                  }
                />
                <span className="name">{healthName(h.name, t)}</span>
                <span className="msg">{h.ok === true ? t('board.health.ok') : h.ok === false ? `${t('board.health.fail')} · ${h.detail}` : t('board.health.unknown')}</span>
              </div>
            ))
          )}
        </div>

        <div className="panel split">
          <div className="ph">
            <h2>{t('board.source.title')}</h2>
            <span className="en">SOURCE</span>
          </div>
          <div className="pb">
            <div className="sbar">
              <i style={{ width: `${pctOf(data.local_requests)}%`, background: 'var(--local)' }} />
              <i style={{ width: `${pctOf(data.tailnet_requests)}%`, background: 'var(--remote)' }} />
              {data.public_requests > 0 && <i style={{ width: `${pctOf(data.public_requests)}%`, background: 'var(--warn)' }} />}
            </div>
            <div className="srow">
              <i style={{ background: 'var(--local)' }} />
              {t('board.chart.local')}
              <b>{fmtInt(data.local_requests)}</b>
              <span className="pct">{pctOf(data.local_requests)}%</span>
            </div>
            <div className="srow">
              <i style={{ background: 'var(--remote)' }} />
              {t('board.chart.tailnet')}
              <b>{fmtInt(data.tailnet_requests)}</b>
              <span className="pct">{pctOf(data.tailnet_requests)}%</span>
            </div>
            {data.public_requests > 0 && (
              <div className="srow">
                <i style={{ background: 'var(--warn)' }} />
                {t('board.chart.public')}
                <b>{fmtInt(data.public_requests)}</b>
                <span className="pct">{pctOf(data.public_requests)}%</span>
              </div>
            )}
            <div className="note">{t('board.source.publicNote')}</div>
          </div>
        </div>

        <div className="panel split">
          <div className="ph">
            <h2>{t('board.route.title')}</h2>
            <span className="en">ROUTE</span>
          </div>
          <div className="pb">
            {data.endpoints.length === 0 ? (
              <div className="note" style={{ borderTop: 0, paddingTop: 0, marginTop: 0 }}>
                {t('board.route.empty')}
              </div>
            ) : (
              data.endpoints.slice(0, 4).map((e) => {
                const pct = endTotal > 0 ? Math.round((e.count / endTotal) * 100) : 0;
                return (
                  <div className="erow" key={e.endpoint}>
                    <span className="name">{endLabel(e.endpoint)}</span>
                    <span className="track">
                      <i style={{ width: `${pct}%` }} />
                    </span>
                    <b>{pct}%</b>
                  </div>
                );
              })
            )}
            <div className="note">
              {snapshot.model_name || '—'} · {t('board.route.total', { n: fmtInt(endTotal) })}
            </div>
          </div>
        </div>

        <div className="panel split">
          <div className="ph">
            <h2>{t('board.speed.title')}</h2>
            <span className="en">SPEED</span>
          </div>
          <div className="pb">
            <div className="dials">
              <MiniDial value={totals.tps !== null ? totals.tps.toFixed(1) : '—'} pct={totals.tps !== null ? totals.tps / 60 : 0} label={t('board.speed.decode')} color="#F5A83E" />
              <MiniDial value={totals.p50 !== null ? (totals.p50 / 1000).toFixed(2) : '—'} pct={totals.p50 !== null ? totals.p50 / 2000 : 0} label={t('board.speed.p50')} color="#49C6B6" />
              <MiniDial value={totals.p95 !== null ? (totals.p95 / 1000).toFixed(2) : '—'} pct={totals.p95 !== null ? totals.p95 / 2000 : 0} label={t('board.speed.p95')} color="#49C6B6" />
            </div>
            <div className="note">
              {t('board.kpi.fail', { n: fmtInt(data.errors) })} · max 2s{data.estimated_ratio !== null ? ` · ${t('board.kpi.estRatio', { pct: Math.round(data.estimated_ratio * 100) })}` : ''}
            </div>
          </div>
        </div>

        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('board.errors.title')}</h2>
            <span className="en">ERRORS · {data.errors}</span>
          </div>
          <div className="pb" style={{ padding: '6px 10px' }}>
            {data.top_errors.length === 0 ? (
              <div className="note" style={{ marginTop: 0, paddingTop: 0, borderTop: 0 }}>
                {t('board.errors.empty')}
              </div>
            ) : (
              data.top_errors.map((err, i) => (
                <div className="logrow" key={`${err.status}-${err.endpoint}-${i}`} style={{ paddingLeft: 0, paddingTop: 5, paddingBottom: 5 }}>
                  <span className="code e">{err.status}</span>
                  <span className="msg" style={{ fontFamily: 'var(--mono)', fontSize: 12 }}>
                    {err.endpoint}
                  </span>
                  <span className="id" style={{ marginLeft: 'auto' }}>
                    {t('board.errors.count', { n: err.count })}
                  </span>
                </div>
              ))
            )}
            <div className="note" style={{ marginTop: 4, paddingTop: 6 }}>
              {t('board.errors.note')}
            </div>
          </div>
        </div>
      </div>
      </div>
    </section>
  );
}

function healthName(name: string, t: (key: I18nKey) => string): string {
  const key = name.toLowerCase();
  if (key.includes('gateway') || name.includes('网关')) return t('board.health.gateway');
  if (key.includes('strata')) return t('board.health.strata');
  if (key.includes('model') || name.includes('模型')) return t('board.health.model');
  if (key.includes('probe') || name.includes('探测')) return t('board.health.probe');
  if (key.includes('remote') || name.includes('远程')) return t('board.health.remote');
  return name;
}

export { sourceColor };
