import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchStats } from '../api';
import { fetchMediaJobs, fetchMediaSnapshot, type MediaJob, type MediaSnapshot } from '../mediaApi';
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
const RANGE_SECS: Record<Range, number> = { today: 0, '24h': 86400, '7d': 7 * 86400, '30d': 30 * 86400 };
const RANGE_CAPS: Record<Range, { jobs: number; wait: number; dur: number }> = {
  today: { jobs: 75, wait: 36, dur: 80 },
  '24h': { jobs: 100, wait: 45, dur: 100 },
  '7d': { jobs: 300, wait: 90, dur: 150 },
  '30d': { jobs: 1200, wait: 180, dur: 240 },
};

type T = (key: I18nKey, vars?: Record<string, string | number>) => string;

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

function Icon({ name }: { name: 'chat' | 'video' }) {
  return name === 'chat' ? (
    <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
      <path d="M3 4.8h14v8.8H9.2L5 16.4v-2.8H3z" />
      <path d="M6.6 8.3h6.8M6.6 11h4.2" />
    </svg>
  ) : (
    <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4" aria-hidden="true">
      <rect x="2.4" y="4.4" width="15.2" height="11.2" />
      <path d="M8.1 7.3l4.6 2.7-4.6 2.7z" fill="currentColor" stroke="none" />
    </svg>
  );
}

function fmtClock(ts: number): string {
  const d = new Date(ts * 1000);
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

function jobKind(job: MediaJob): 'video' | 'image' | 'upscale' | 'swap' {
  const s = `${job.kind} ${job.recipe_json}`.toLowerCase();
  if (s.includes('upscal') || s.includes('relayvsr')) return 'upscale';
  if (s.includes('swap') || s.includes('viggle')) return 'swap';
  if (s.includes('image')) return 'image';
  return 'video';
}

function jobDurationSec(job: MediaJob): number | null {
  if (typeof job.elapsed_ms === 'number' && job.elapsed_ms > 0) return job.elapsed_ms / 1000;
  if (job.started_at && job.finished_at) return Math.max(0, job.finished_at - job.started_at);
  return null;
}

function percentile(values: number[], p: number): number {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  return sorted[Math.min(sorted.length - 1, Math.floor((sorted.length - 1) * p))];
}

interface ViewBar {
  label: string;
  value: number;
}

interface ViewErrors {
  time: string;
  title: string;
  detail: string;
}

interface ViewMetrics {
  total: number;
  success: number;
  failed: number;
  successRate: number;
  avgDur: number;
  p95Dur: number;
  videoAvg: number;
  imageAvg: number;
  waitAvg: number;
  vramPeak: number;
  mix: { video: number; image: number; upscale: number };
  bars: ViewBar[];
  peak: ViewBar | null;
  errors: ViewErrors[];
}

function buildBuckets(range: Range): ViewBar[] {
  const now = new Date();
  if (range === '7d') {
    return Array.from({ length: 7 }, (_, i) => {
      const d = new Date(now.getTime() - (6 - i) * 86400_000);
      return { label: `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`, value: 0 };
    });
  }
  if (range === '30d') {
    return Array.from({ length: 30 }, (_, i) => {
      const d = new Date(now.getTime() - (29 - i) * 86400_000);
      return { label: `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`, value: 0 };
    });
  }
  return Array.from({ length: 24 }, (_, i) => ({ label: `${String(i).padStart(2, '0')}:00`, value: 0 }));
}

function bucketOf(job: MediaJob, range: Range, buckets: ViewBar[]): number {
  const d = new Date(job.created_at * 1000);
  if (range === '7d' || range === '30d') {
    const key = `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`;
    return buckets.findIndex((b) => b.label === key);
  }
  return d.getHours();
}

function viewMetricsFromJobs(
  jobs: MediaJob[],
  media: MediaSnapshot | null,
  range: Range,
  peakVram: number,
  t: T,
): ViewMetrics {
  const nowSec = Math.floor(Date.now() / 1000);
  const now = new Date();
  const start = range === 'today'
    ? new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime() / 1000
    : nowSec - RANGE_SECS[range];
  const selected = jobs.filter((j) => j.created_at >= start);
  const succeeded = selected.filter((j) => j.status === 'succeeded').length;
  const failed = selected.filter((j) => j.status === 'failed' || j.status === 'interrupted' || j.status === 'canceled').length;
  const durations = selected.map(jobDurationSec).filter((v): v is number => v !== null);
  const avg = (xs: number[]) => (xs.length > 0 ? xs.reduce((a, b) => a + b, 0) / xs.length : 0);
  const videoDurs = selected.filter((j) => jobKind(j) === 'video').map(jobDurationSec).filter((v): v is number => v !== null);
  const imageDurs = selected.filter((j) => jobKind(j) === 'image').map(jobDurationSec).filter((v): v is number => v !== null);
  const waits = selected
    .map((j) => (j.started_at ? j.started_at - j.created_at : j.status === 'queued' ? nowSec - j.created_at : 0))
    .filter((v) => v >= 0);
  const mix = { video: 0, image: 0, upscale: 0 };
  for (const j of selected) {
    const k = jobKind(j);
    if (k === 'video') mix.video += 1;
    else if (k === 'image') mix.image += 1;
    else mix.upscale += 1;
  }
  const buckets = buildBuckets(range);
  for (const j of selected) {
    const idx = bucketOf(j, range, buckets);
    if (idx >= 0) buckets[idx].value += 1;
  }
  let peak = buckets[0] ?? null;
  for (const b of buckets) if (peak === null || b.value > peak.value) peak = b;
  const gpuVram = media?.gpu.gpus?.[0]?.vram_used_mb;
  const currentVram = gpuVram ? gpuVram / 1024 : 0;
  const errors: ViewErrors[] = selected
    .filter((j) => j.status === 'failed' || j.status === 'interrupted' || j.status === 'canceled')
    .slice(-6)
    .reverse()
    .map((j) => ({
      time: fmtClock(j.finished_at ?? j.created_at),
      title: j.status === 'canceled' ? t('vboard.canceled') : j.error_code || j.status,
      detail: t('vboard.errLine', {
        id: j.id,
        kind: jobKind(j),
        detail: j.error_detail || (j.status === 'canceled' ? t('vboard.userCancel') : j.status),
      }),
    }));
  return {
    total: selected.length,
    success: succeeded,
    failed,
    successRate: selected.length > 0 ? Math.round((succeeded / selected.length) * 1000) / 10 : 0,
    avgDur: avg(durations),
    p95Dur: percentile(durations, 0.95),
    videoAvg: avg(videoDurs),
    imageAvg: avg(imageDurs),
    waitAvg: avg(waits),
    vramPeak: Math.max(peakVram, currentVram),
    mix,
    bars: buckets,
    peak: peak && peak.value > 0 ? peak : null,
    errors,
  };
}

function demoViewMetrics(range: Range, t: T): ViewMetrics {
  const scale = range === 'today' ? 1 : range === '24h' ? 1.15 : range === '7d' ? 5.2 : 18.4;
  const pattern = [1, 2, 1, 2, 1, 3, 2, 4, 3, 5, 4, 7, 6, 5, 7, 4, 3, 2, 2, 1, 1, 1, 1, 1];
  const bars = buildBuckets(range).map((b, i) => ({
    ...b,
    value: Math.round((range === '7d' || range === '30d' ? 4 + ((i * 7) % 9) : pattern[i % pattern.length]) * scale),
  }));
  let peak = bars[0];
  for (const b of bars) if (b.value > peak.value) peak = b;
  return {
    total: Math.round(42 * scale),
    success: Math.round(40 * scale),
    failed: Math.round(2 * scale),
    successRate: 95.2,
    avgDur: 38.4,
    p95Dur: 72.1,
    videoAvg: 54,
    imageAvg: 6,
    waitAvg: 12.4,
    vramPeak: 6.1,
    mix: { video: Math.round(18 * scale), image: Math.round(20 * scale), upscale: Math.round(4 * scale) },
    bars,
    peak,
    errors: [
      { time: '15:57', title: 'CUDA OOM', detail: t('vboard.errLine', { id: 'job_8ef0', kind: t('vboard.demoVideo'), detail: t('vboard.demoOom') }) },
      { time: '14:10', title: t('vboard.canceled'), detail: t('vboard.errLine', { id: 'job_8e51', kind: t('vboard.demoVideo'), detail: t('vboard.userCancel') }) },
    ],
  };
}

interface HealthRow {
  name: string;
  tone: 'ok' | 'warn' | 'err';
  text: string;
}

function viewHealth(media: MediaSnapshot | null, snapshot: ServiceSnapshot, demo: boolean, t: T): HealthRow[] {
  const langOwner = snapshot.state === 'available';
  const queued = demo ? 1 : media?.counts.queued ?? 0;
  const running = demo ? 0 : media?.counts.running ?? 0;
  const installed = demo ? 3 : media?.readiness.installed_models ?? 0;
  const total = demo ? 3 : media?.readiness.total_models ?? 0;
  const engineReady = demo ? true : !!(media?.readiness.engine_ready ?? media?.engine.available);
  const ffmpegReady = demo ? true : !!media?.readiness.ffmpeg_ready;
  const modelsReady = demo ? true : !!media?.readiness.models_ready;
  const apiOk = demo ? true : snapshot.state === 'available' || !!media?.readiness.ready;
  return [
    { name: t('vboard.tela'), tone: engineReady ? 'ok' : 'err', text: engineReady ? t('board.health.ok') : t('board.health.fail') },
    { name: t('vboard.ffmpeg'), tone: ffmpegReady ? 'ok' : 'err', text: ffmpegReady ? t('board.health.ok') : t('board.health.fail') },
    { name: t('vboard.models'), tone: modelsReady ? 'ok' : 'warn', text: t('vboard.healthModels', { done: installed, total }) },
    { name: t('vboard.api'), tone: apiOk ? 'ok' : 'warn', text: apiOk ? t('vboard.healthCallable') : t('board.health.unknown') },
    { name: t('vboard.queue'), tone: queued > 0 ? 'warn' : 'ok', text: queued > 0 ? t('vboard.healthQueueWait', { n: queued }) : t('vboard.healthQueueIdle') },
    {
      name: t('vboard.gpu0'),
      tone: langOwner || running > 0 ? 'warn' : 'ok',
      text: langOwner ? t('vboard.healthGpuLang') : running > 0 ? t('vboard.healthGpuView') : t('vboard.healthGpuFree'),
    },
  ];
}

function GpuTimeline({ demo, owner, t }: { demo: boolean; owner: 'lang' | 'view' | null; t: T }) {
  const rects = demo ? (
    <>
      <rect x="0" y="30" width="190" height="26" fill="#F5A83E" opacity=".82" />
      <rect x="190" y="28" width="30" height="40" fill="#33383C" />
      <rect x="310" y="28" width="30" height="40" fill="#33383C" />
      <rect x="340" y="30" width="260" height="26" fill="#F5A83E" opacity=".82" />
      <rect x="220" y="68" width="90" height="26" fill="#49C6B6" opacity=".8" />
    </>
  ) : owner ? (
    <rect
      x="460"
      y={owner === 'lang' ? 30 : 68}
      width="140"
      height="26"
      fill={owner === 'lang' ? '#F5A83E' : '#49C6B6'}
      opacity=".82"
    />
  ) : null;
  return (
    <div className="panel d-tl" style={{ gridColumn: 'span 8' }}>
      <div className="ph">
        <h2>{t('vboard.gpuTimeline')}</h2>
        <span className="en">GPU TIMELINE</span>
        <div className="r chain-note">{t(demo ? 'vboard.gpuLaneNote' : 'vboard.gpuLiveNote')}</div>
      </div>
      <div className="chart-legend">
        <span><i style={{ background: 'var(--local)' }} />{t('vboard.laneLang')}</span>
        <span><i style={{ background: 'var(--remote)' }} />{t('vboard.laneView')}</span>
        <span><i style={{ background: '#33383C' }} />{t('vboard.laneSwitch')}</span>
      </div>
      <div className="mk-chart" style={{ paddingBottom: 0 }}>
        <svg viewBox="0 0 600 104" preserveAspectRatio="none" aria-hidden="true">
          <g fontFamily="Consolas,Cascadia Mono,monospace" fontSize="11" fill="#A8ADA9">
            <text x="0" y="26">{t('vboard.laneLang')}</text>
            <text x="0" y="78">{t('vboard.laneView')}</text>
          </g>
          <path d="M0 44H600M0 94H600" stroke="#24272A" strokeWidth="1" />
          {rects}
        </svg>
      </div>
      <div className="xlab" style={{ margin: '0 12px 8px' }}>
        <span>00:00</span>
        <span>08:00</span>
        <span>16:00</span>
        <span>{langNow()}</span>
      </div>
    </div>
  );
}

function langNow(): string {
  const d = new Date();
  return `${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

function HealthPanel({ rows, t }: { rows: HealthRow[]; t: T }) {
  return (
    <div className="panel" style={{ gridColumn: 'span 4' }}>
      <div className="ph">
        <h2>{t('board.health.title')}</h2>
        <span className="en">HEALTH</span>
        <div className="r chain-note">{t('board.health.sample')}</div>
      </div>
      {rows.map((row) => (
        <div className="mk-ready" key={row.name}>
          <span>{row.name}</span>
          <span className="r"><span className={`row-status ${row.tone}`}><i />{row.text}</span></span>
        </div>
      ))}
    </div>
  );
}

function DistributionPanel({ bars, legendColor, legendLabel, peak, title, t }: {
  bars: ViewBar[];
  legendColor: string;
  legendLabel: string;
  peak: ViewBar | null;
  title: string;
  t: T;
}) {
  const [mode, setMode] = useState<'chart' | 'table'>('chart');
  const [tip, setTip] = useState<number | null>(null);
  const max = niceMax(Math.max(1, ...bars.map((b) => b.value)));
  const total = bars.reduce((a, b) => a + b.value, 0);
  const summary = t('chart.summary', {
    label: legendLabel,
    n: bars.length,
    total,
    peak: peak?.value ?? 0,
    at: peak?.label ?? '—',
  });
  const moveTip = (delta: number) => {
    if (bars.length === 0) return;
    setTip((i) => (i === null ? 0 : Math.max(0, Math.min(bars.length - 1, i + delta))));
  };
  const onKey = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'ArrowRight') { e.preventDefault(); moveTip(tip === null ? 0 : 1); }
    else if (e.key === 'ArrowLeft') { e.preventDefault(); moveTip(tip === null ? 0 : -1); }
    else if (e.key === 'Home') { e.preventDefault(); setTip(0); }
    else if (e.key === 'End') { e.preventDefault(); setTip(bars.length > 0 ? bars.length - 1 : null); }
    else if (e.key === 'Escape') setTip(null);
  };
  return (
    <div className="panel" style={{ gridColumn: 'span 8' }}>
      <div className="ph">
        <h2>{title}</h2>
        <span className="en">DISTRIBUTION</span>
        <div className="r">
          <span className="chain-note">{t('vboard.byHour')}</span>
          <div className="seg mini">
            <button className={mode === 'chart' ? 'on' : ''} onClick={() => setMode('chart')}>{t('dlg.chartView')}</button>
            <button className={mode === 'table' ? 'on' : ''} onClick={() => setMode('table')}>{t('dlg.tableView')}</button>
          </div>
        </div>
      </div>
      <div className="chart-legend">
        <span><i style={{ background: legendColor }} />{legendLabel}</span>
        {peak && <span className="sp">{t('board.chart.peak', { v: peak.value, t: peak.label })}</span>}
      </div>
      {mode === 'chart' ? (
        <>
          <div
            className="mk-chart chart-focusable"
            style={{ position: 'relative' }}
            tabIndex={0}
            role="group"
            aria-label={summary}
            onKeyDown={onKey}
            onBlur={() => setTip(null)}
          >
            {tip !== null && bars[tip] && (
              <div className="chart-tip" style={{ left: `${((tip + 0.5) / Math.max(1, bars.length)) * 100}%` }}>
                {t('chart.tip', { label: bars[tip].label, value: bars[tip].value })}
              </div>
            )}
            <svg viewBox="0 0 600 180" preserveAspectRatio="none" aria-hidden="true">
              <g stroke="#24272A" strokeWidth="1"><path d="M0 30H600M0 70H600M0 110H600M0 150H600" /></g>
              <g fill={legendColor} opacity=".75">
                {bars.map((b, i) => {
                  const w = 600 / bars.length;
                  const h = (b.value / max) * 140;
                  return (
                    <rect
                      key={i}
                      x={i * w + w * 0.25}
                      y={150 - h}
                      width={Math.max(3, w * 0.5)}
                      height={h}
                      opacity={tip === null || tip === i ? 1 : 0.45}
                      onMouseEnter={() => setTip(i)}
                      onMouseLeave={() => setTip(null)}
                    />
                  );
                })}
              </g>
            </svg>
          </div>
          <div className="xlab" style={{ margin: '0 12px 6px' }}>
            <span>{bars[0]?.label ?? ''}</span>
            <span>{bars[Math.floor(bars.length / 2)]?.label ?? ''}</span>
            <span>{bars[bars.length - 1]?.label ?? ''}</span>
          </div>
        </>
      ) : (
        <div className="tablewrap" style={{ maxHeight: 190 }}>
          <table className="chart-table">
            <thead><tr><th>{t('vboard.byHour')}</th><th>{legendLabel}</th></tr></thead>
            <tbody>
              {bars.map((b, i) => (
                <tr key={i}><td>{b.label}</td><td>{b.value}</td></tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      <div className="chart-summary">{summary}</div>
    </div>
  );
}

function ErrorsPanel({ errors, count, t }: { errors: ViewErrors[]; count: number; t: T }) {
  return (
    <div className="panel" style={{ gridColumn: 'span 4' }}>
      <div className="ph">
        <h2>{t('board.errors.title')}</h2>
        <span className="en">ERRORS</span>
        <div className="r chain-note">{count}</div>
      </div>
      <div className="pb" style={{ paddingTop: 4, paddingBottom: 6 }}>
        {errors.length === 0 ? (
          <div className="note" style={{ marginTop: 0, paddingTop: 0, borderTop: 0 }}>{t('vboard.errorsEmpty')}</div>
        ) : (
          errors.map((e, i) => (
            <div className="mk-ev" key={`${e.time}-${i}`} style={{ padding: '6px 0' }}>
              <span className="time">{e.time}</span>
              <div className="body">
                <div className="line1"><b>{e.title}</b></div>
                <div className="line2">{e.detail}</div>
              </div>
            </div>
          ))
        )}
      </div>
    </div>
  );
}

export default function Board({ snapshot, lang, domain, demo, onCopy }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [range, setRange] = useState<Range>('today');
  const [langChartMode, setLangChartMode] = useState<'chart' | 'table'>('chart');
  const [langTip, setLangTip] = useState<number | null>(null);
  const caps = RANGE_CAPS[range];
  const [stats, setStats] = useState<StatsTotals | null>(null);
  const [media, setMedia] = useState<MediaSnapshot | null>(null);
  const [jobs, setJobs] = useState<MediaJob[]>([]);
  const peakVramRef = useRef(0);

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

  useEffect(() => {
    if (demo) {
      setMedia(null);
      setJobs([]);
      return;
    }
    let alive = true;
    const poll = async () => {
      const [m, j] = await Promise.all([fetchMediaSnapshot(), fetchMediaJobs()]);
      if (!alive) return;
      setMedia(m);
      setJobs(j);
      const vram = m?.gpu.gpus?.[0]?.vram_used_mb;
      if (vram) peakVramRef.current = Math.max(peakVramRef.current, vram / 1024);
    };
    poll();
    const timer = window.setInterval(poll, 4000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [demo]);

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

  const view = demo
    ? demoViewMetrics(range, t)
    : viewMetricsFromJobs(jobs, media, range, peakVramRef.current, t);
  const viewHealthRows = viewHealth(media, snapshot, demo, t);
  const langErrors: ViewErrors[] = [
    ...data.top_errors.slice(0, 3).map((e) => ({
      time: '—',
      title: `HTTP ${e.status}`,
      detail: `${e.endpoint} · ${t('board.errors.count', { n: e.count })}`,
    })),
    ...view.errors,
  ].slice(0, 6);
  const gpuOwner: 'lang' | 'view' | null = demo
    ? 'lang'
    : snapshot.state === 'available'
      ? 'lang'
      : (media?.counts.running ?? 0) > 0
        ? 'view'
        : null;

  const exportJson = () => {
    onCopy(JSON.stringify(domain === 'view' ? { range, ...view } : data, null, 2).slice(0, 1800));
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
          {snapshot.host_name} · {snapshot.platform} · {data.generated_at} · {t(domain === 'view' ? 'domain.view' : 'domain.lang')}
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
        {domain === 'view' ? (
          <div className="grid">
            {/* View service card */}
            <div className="panel" style={{ gridColumn: 'span 12' }}>
              <div className="ph">
                <h2>{t('vboard.serviceCard')}</h2>
                <span className="en">VIEW SERVICE</span>
                <div className="r">
                  <span className="pill view">{t('domain.view')}</span>
                  <span className="chain-note">{t(range === 'today' ? 'board.rangeToday' : range === '24h' ? 'board.range24h' : range === '7d' ? 'board.range7d' : 'board.range30d')}</span>
                </div>
              </div>
              <div className="score-row">
                <div className="name">
                  <span className="mk-ico teal sm"><Icon name="video" /></span>
                  <span><b>{t('vboard.viewService')}</b><span>MEDIA API</span></span>
                </div>
                <div className="score-metrics">
                  <div className="m"><div className="v">{fmtInt(view.total)}<small>{t('vboard.unitJobs')}</small></div><div className="k">{t('vboard.totalJobs')}</div></div>
                  <div className="m"><div className="v">{view.successRate.toFixed(1)}<small>%</small></div><div className="k">{t('vboard.successRate')}</div></div>
                  <div className="m"><div className="v">{view.avgDur.toFixed(1)}<small>s</small></div><div className="k">{t('vboard.avgDur')}</div></div>
                  <div className="m"><div className="v">{view.vramPeak.toFixed(1)}<small>GB</small></div><div className="k">{t('vboard.vramPeak')}</div></div>
                </div>
              </div>
            </div>

            <div className="panel kpi" style={{ gridColumn: 'span 3' }}>
              <div className="l"><span className="ix">01</span>{t('vboard.totalJobs')} <em>{t('vboard.kpiJobs')}</em></div>
              <div className="v">{fmtInt(view.total)}<span>{t('vboard.unitJobs')}</span></div>
              <Scale pct={view.total > 0 ? Math.min(100, (view.total / caps.jobs) * 100) : 0} color="remote" />
              <div className="sub">{t('vboard.jobMix', { v: view.mix.video, i: view.mix.image, u: view.mix.upscale })}</div>
            </div>
            <div className="panel kpi" style={{ gridColumn: 'span 3' }}>
              <div className="l"><span className="ix">02</span>{t('vboard.successRate')} <em>{t('vboard.kpiOk')}</em></div>
              <div className="v">{view.successRate.toFixed(1)}<span>%</span></div>
              <Scale pct={view.successRate} color="remote" />
              <div className="sub">{t('vboard.okFail', { ok: fmtInt(view.success), fail: fmtInt(view.failed) })}</div>
            </div>
            <div className="panel kpi" style={{ gridColumn: 'span 3' }}>
              <div className="l"><span className="ix">03</span>{t('vboard.avgDur')} <em>{t('vboard.kpiDur')}</em></div>
              <div className="v">{view.avgDur.toFixed(1)}<span>s</span></div>
              <Scale pct={(view.avgDur / caps.dur) * 100} color="remote" />
              <div className="sub">{t('vboard.durMix', { v: view.videoAvg.toFixed(0), i: view.imageAvg.toFixed(0), p: view.p95Dur.toFixed(1) })}</div>
            </div>
            <div className="panel kpi" style={{ gridColumn: 'span 3' }}>
              <div className="l"><span className="ix">04</span>{t('vboard.waitGpu')} <em>{t('vboard.kpiWait')}</em></div>
              <div className="v">{view.waitAvg.toFixed(1)}<span>s</span></div>
              <Scale pct={(view.waitAvg / caps.wait) * 100} />
              <div className="sub">{t('vboard.mutexHint')}</div>
            </div>

            <DistributionPanel
              bars={view.bars}
              legendColor="#49C6B6"
              legendLabel={t('vboard.viewJobs')}
              peak={view.peak}
              title={t('vboard.dist')}
              t={t}
            />
            <HealthPanel rows={viewHealthRows} t={t} />
            <GpuTimeline demo={demo} owner={gpuOwner} t={t} />
            <ErrorsPanel errors={view.errors} count={view.failed} t={t} />
          </div>
        ) : (
          <div className="grid">
            {/* Language service card */}
            <div className="panel" style={{ gridColumn: 'span 12' }}>
              <div className="ph">
                <h2>{t('vboard.serviceCard')}</h2>
                <span className="en">LANG SERVICE</span>
                <div className="r">
                  <span className="pill lang">{t('domain.lang')}</span>
                  <span className="chain-note">{t(range === 'today' ? 'board.rangeToday' : range === '24h' ? 'board.range24h' : range === '7d' ? 'board.range7d' : 'board.range30d')}</span>
                </div>
              </div>
              <div className="score-row">
                <div className="name">
                  <span className="mk-ico amber sm"><Icon name="chat" /></span>
                  <span><b>{t('vboard.langService')}</b><span>LLM SERVICE</span></span>
                </div>
                <div className="score-metrics">
                  <div className="m"><div className="v">{fmtInt(totals.req)}<small>{t('board.kpi.times')}</small></div><div className="k">{t('vboard.req')}</div></div>
                  <div className="m"><div className="v">{data.requests > 0 ? ((data.success / data.requests) * 100).toFixed(1) : '—'}<small>%</small></div><div className="k">{t('vboard.successRate')}</div></div>
                  <div className="m"><div className="v">{totals.tps !== null ? totals.tps.toFixed(1) : '—'}<small>tok/s</small></div><div className="k">{t('vboard.decode')}</div></div>
                  <div className="m"><div className="v">{snapshot.resources?.memory_used_gb?.toFixed(1) ?? '—'}<small>GB</small></div><div className="k">{t('vboard.vramPeak')}</div></div>
                </div>
              </div>
            </div>

            <div className="panel kpi">
              <div className="l"><span className="ix">01</span>{t('board.kpi.req')} <em>REQ</em></div>
              <div className="v">{fmtInt(totals.req)}<span>{t('board.kpi.times')}</span></div>
              <Scale pct={(totals.req / maxReq) * 100} />
              <div className="range"><span>{t('board.kpi.rangeLow')}</span><span>{fmtInt(maxReq)}</span></div>
              <div className="sub">{t('board.kpi.success', { n: fmtInt(data.success) })} · {t('board.kpi.fail', { n: fmtInt(data.errors) })}</div>
            </div>
            <div className="panel kpi">
              <div className="l"><span className="ix">02</span>{t('board.kpi.tok')} <em>TOK</em></div>
              <div className="v">{fmtCompact(totals.tok)}{data.estimated_ratio !== null && <span className="est">{t('board.kpi.estRatio', { pct: Math.round(data.estimated_ratio * 100) })}</span>}</div>
              <Scale pct={(totals.tok / maxTok) * 100} color="remote" />
              <div className="range"><span>{t('board.kpi.rangeLow')}</span><span>{fmtCompact(maxTok)}</span></div>
              <div className="sub">{t('board.kpi.in', { v: fmtCompact(totals.tokIn) })} · {t('board.kpi.out', { v: fmtCompact(totals.tokOut) })}</div>
            </div>
            <div className="panel kpi">
              <div className="l"><span className="ix">03</span>{t('board.kpi.ses')} <em>SES</em></div>
              <div className="v">{fmtInt(totals.sessions)}</div>
              <Scale pct={(totals.sessions / maxSes) * 100} color="remote" />
              <div className="range"><span>{t('board.kpi.rangeLow')}</span><span>{fmtInt(maxSes)}</span></div>
              <div className="sub">{t('board.kpi.sessionsHint')}</div>
            </div>
            <div className="panel kpi">
              <div className="l"><span className="ix">04</span>{t('board.kpi.dec')} <em>DEC</em></div>
              <div className="v">{totals.tps !== null ? totals.tps.toFixed(1) : '—'}<span>{t('board.kpi.rateUnit')}</span></div>
              <Scale pct={totals.tps !== null ? (totals.tps / 60) * 100 : 0} />
              <div className="range"><span>0</span><span>60 tok/s</span></div>
              <div className="sub">{t('board.kpi.decodeHint')}</div>
            </div>
            <div className="panel kpi">
              <div className="l"><span className="ix">05</span>{t('board.kpi.ttft')} <em>TTFT</em></div>
              <div className="v">{ttftText}<span>{ttftUnit}</span></div>
              <Scale pct={p95Sec !== null ? Math.min(100, (p95Sec / 2) * 100) : 0} />
              <div className="range"><span>0</span><span>2.0s · {t('board.kpi.ttftHint')}</span></div>
              <div className="sub">{t('board.kpi.p50', { v: fmtMs(totals.p50) })}</div>
            </div>
            <div className="panel kpi">
              <div className="l"><span className="ix">06</span>{t('board.kpi.up')} <em>UP</em></div>
              <div className="v">{totals.up !== null ? (totals.up * 100).toFixed(1) : '—'}<span>%</span></div>
              <Scale pct={totals.up !== null ? totals.up * 100 : 0} color="remote" />
              <div className="range"><span>0</span><span>100%</span></div>
              <div className="sub">{t('board.kpi.upHint')}</div>
            </div>

            <div className="panel chart">
              <div className="ph">
                <h2>{t('board.chart.title')}</h2>
                <span className="en">REQ / HOUR</span>
                <div className="r">
                  {peak && peak.value > 0 && <span style={{ fontFamily: 'var(--mono)', fontSize: 10, color: '#C99553' }}>{t('board.chart.peak', { v: peak.value, t: peak.label })}</span>}
                  <div className="seg mini">
                    <button className={langChartMode === 'chart' ? 'on' : ''} onClick={() => setLangChartMode('chart')}>{t('dlg.chartView')}</button>
                    <button className={langChartMode === 'table' ? 'on' : ''} onClick={() => setLangChartMode('table')}>{t('dlg.tableView')}</button>
                  </div>
                  <span className="legend">
                    <span><i style={{ background: 'var(--local)' }} />{t('board.chart.local')}<b>{fmtInt(data.local_requests)}</b></span>
                    <span><i style={{ background: 'var(--remote)' }} />{t('board.chart.tailnet')}<b>{fmtInt(data.tailnet_requests)}</b></span>
                  </span>
                </div>
              </div>
              <div className="pb">
                <div className="live">
                  <span className="livedot" /><span className="lk">LIVE</span>
                  <span className="k">{t('board.liveRow.decode')}</span>
                  <span className="v">{live?.decode_tps !== null && live?.decode_tps !== undefined ? live.decode_tps.toFixed(1) : '—'}</span>
                  <span className="u">tok/s</span><span className="sp" />
                  <span className="k">{t('board.liveRow.req')}</span>
                  <span className="reqv">{live?.request_rate !== null && live?.request_rate !== undefined ? live.request_rate.toFixed(2) : '—'}</span>
                  <span className="u">/s</span>
                  <span className="k">{t('board.liveRow.slots')}</span>
                  <span className="v">{live?.slots_in_use ?? '—'}</span>
                  <span className="u">/ {live?.slots_max ?? '—'}</span>
                  <span className="k">{t('board.liveRow.queue')}</span>
                  <span className="v">{live?.queue_length ?? '—'}</span>
                </div>
                {langChartMode === 'chart' ? (
                  <>
                    <div
                      className="plot chart-focusable"
                      tabIndex={0}
                      role="group"
                      aria-label={t('chart.summary', {
                        label: t('vboard.langReqs'),
                        n: bars.rows.length,
                        total: sourceTotal,
                        peak: peak?.value ?? 0,
                        at: peak?.label ?? '—',
                      })}
                      onKeyDown={(e) => {
                        if (bars.rows.length === 0) return;
                        if (e.key === 'ArrowRight') {
                          e.preventDefault();
                          setLangTip((i) => (i === null ? 0 : Math.min(bars.rows.length - 1, i + 1)));
                        } else if (e.key === 'ArrowLeft') {
                          e.preventDefault();
                          setLangTip((i) => (i === null ? 0 : Math.max(0, i - 1)));
                        } else if (e.key === 'Home') {
                          e.preventDefault();
                          setLangTip(0);
                        } else if (e.key === 'End') {
                          e.preventDefault();
                          setLangTip(bars.rows.length - 1);
                        } else if (e.key === 'Escape') {
                          setLangTip(null);
                        }
                      }}
                      onBlur={() => setLangTip(null)}
                    >
                      {langTip !== null && bars.rows[langTip] && (
                        <div className="chart-tip" style={{ left: `${((langTip + 0.5) / Math.max(1, bars.rows.length)) * 100}%` }}>
                          {bars.rows[langTip].hour} · {t('board.tipLocal', { v: bars.rows[langTip].local })} · {t('board.tipTailnet', { v: bars.rows[langTip].tailnet })}
                          {bars.rows[langTip].public > 0 ? ` · ${t('board.tipPublic', { v: bars.rows[langTip].public })}` : ''}
                        </div>
                      )}
                      {Array.from({ length: 5 }, (_, g) => (
                        <div key={g} className={g === 0 || g === 4 ? 'gl major' : 'gl'} style={{ top: `${g * 25}%` }}>
                          <span className="ylab">{g === 4 ? fmtInt(bars.max) : g === 0 ? '0' : Math.round(((4 - g) * bars.max) / 4)}</span>
                        </div>
                      ))}
                      <div className="bars">
                        {bars.rows.length === 0 ? (
                          <div className="muted small" style={{ margin: 'auto' }}>{t('board.chart.empty')}</div>
                        ) : (
                          bars.rows.map((b, i) => {
                            const total = b.local + b.tailnet + b.public;
                            const h = (total / bars.max) * 100;
                            const seg = (n: number) => (total > 0 ? `${(n / total) * 100}%` : '0%');
                            return (
                              <div
                                className={`bar${langTip === i ? ' focus' : ''}`}
                                key={`${b.hour}-${i}`}
                                onMouseEnter={() => setLangTip(i)}
                                onMouseLeave={() => setLangTip(null)}
                              >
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
                  </>
                ) : (
                  <div className="tablewrap" style={{ maxHeight: 190 }}>
                    <table className="chart-table">
                      <thead><tr><th>{t('vboard.byHour')}</th><th>{t('board.chart.local')}</th><th>{t('board.chart.tailnet')}</th><th>{t('board.chart.public')}</th></tr></thead>
                      <tbody>
                        {bars.rows.map((b, i) => (
                          <tr key={i}><td>{b.hour}</td><td>{b.local}</td><td>{b.tailnet}</td><td>{b.public}</td></tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
                <div className="chart-summary">
                  {t('chart.summary', {
                    label: t('vboard.langReqs'),
                    n: bars.rows.length,
                    total: sourceTotal,
                    peak: peak?.value ?? 0,
                    at: peak?.label ?? '—',
                  })}
                </div>
              </div>
            </div>

            <div className="panel health">
              <div className="ph">
                <h2>{t('board.health.title')}</h2>
                <span className="en">{healthKnown > 0 ? t('board.health.summary', { ok: healthOk, total: healthKnown }) : t('board.health.unknown')}</span>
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
                    <span className="led" style={h.ok === true ? undefined : h.ok === false ? { background: 'var(--err)', boxShadow: 'none' } : { background: '#3A3D40', boxShadow: 'none' }} />
                    <span className="name">{healthName(h.name, t)}</span>
                    <span className="msg">{h.ok === true ? t('board.health.ok') : h.ok === false ? `${t('board.health.fail')} · ${h.detail}` : t('board.health.unknown')}</span>
                  </div>
                ))
              )}
            </div>

            <GpuTimeline demo={demo} owner={gpuOwner} t={t} />
            <ErrorsPanel errors={langErrors} count={data.errors} t={t} />

            <div className="panel split">
              <div className="ph"><h2>{t('board.source.title')}</h2><span className="en">SOURCE</span></div>
              <div className="pb">
                <div className="sbar">
                  <i style={{ width: `${pctOf(data.local_requests)}%`, background: 'var(--local)' }} />
                  <i style={{ width: `${pctOf(data.tailnet_requests)}%`, background: 'var(--remote)' }} />
                  {data.public_requests > 0 && <i style={{ width: `${pctOf(data.public_requests)}%`, background: 'var(--warn)' }} />}
                </div>
                <div className="srow"><i style={{ background: 'var(--local)' }} />{t('board.chart.local')}<b>{fmtInt(data.local_requests)}</b><span className="pct">{pctOf(data.local_requests)}%</span></div>
                <div className="srow"><i style={{ background: 'var(--remote)' }} />{t('board.chart.tailnet')}<b>{fmtInt(data.tailnet_requests)}</b><span className="pct">{pctOf(data.tailnet_requests)}%</span></div>
                {data.public_requests > 0 && <div className="srow"><i style={{ background: 'var(--warn)' }} />{t('board.chart.public')}<b>{fmtInt(data.public_requests)}</b><span className="pct">{pctOf(data.public_requests)}%</span></div>}
                <div className="note">{t('board.source.publicNote')}</div>
              </div>
            </div>

            <div className="panel split">
              <div className="ph"><h2>{t('board.route.title')}</h2><span className="en">ROUTE</span></div>
              <div className="pb">
                {data.endpoints.length === 0 ? (
                  <div className="note" style={{ borderTop: 0, paddingTop: 0, marginTop: 0 }}>{t('board.route.empty')}</div>
                ) : (
                  data.endpoints.slice(0, 4).map((e) => {
                    const pct = endTotal > 0 ? Math.round((e.count / endTotal) * 100) : 0;
                    return (
                      <div className="erow" key={e.endpoint}>
                        <span className="name">{endLabel(e.endpoint)}</span>
                        <span className="track"><i style={{ width: `${pct}%` }} /></span>
                        <b>{pct}%</b>
                      </div>
                    );
                  })
                )}
                <div className="note">{snapshot.model_name || '—'} · {t('board.route.total', { n: fmtInt(endTotal) })}</div>
              </div>
            </div>

            <div className="panel split">
              <div className="ph"><h2>{t('board.speed.title')}</h2><span className="en">SPEED</span></div>
              <div className="pb">
                <div className="dials">
                  <MiniDial value={totals.tps !== null ? totals.tps.toFixed(1) : '—'} pct={totals.tps !== null ? totals.tps / 60 : 0} label={t('board.speed.decode')} color="#F5A83E" />
                  <MiniDial value={totals.p50 !== null ? (totals.p50 / 1000).toFixed(2) : '—'} pct={totals.p50 !== null ? totals.p50 / 2000 : 0} label={t('board.speed.p50')} color="#49C6B6" />
                  <MiniDial value={totals.p95 !== null ? (totals.p95 / 1000).toFixed(2) : '—'} pct={totals.p95 !== null ? totals.p95 / 2000 : 0} label={t('board.speed.p95')} color="#49C6B6" />
                </div>
                <div className="note">{t('board.kpi.fail', { n: fmtInt(data.errors) })} · max 2s{data.estimated_ratio !== null ? ` · ${t('board.kpi.estRatio', { pct: Math.round(data.estimated_ratio * 100) })}` : ''}</div>
              </div>
            </div>
          </div>
        )}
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
