import { useEffect, useState, type CSSProperties } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchEngines, type EngineProbe } from '../api';
import { useInstallProgressMap } from '../InstallProgress';
import CopyButton from '../CopyButton';
import type { Lang, Page, RequestRow, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  demoMode: 'first' | 'stopped' | 'running' | null;
  onDemoMode: (m: 'first' | 'stopped' | 'running') => void;
  onStart: () => void;
  onStop: () => void;
  onGo: (page: Page) => void;
  onCopy: (value: string) => void;
}

function fmtDuration(seconds: number): string {
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  return h > 0 ? `${h}h ${m}m` : `${m}m`;
}

function fmtMs(ms: number | null | undefined): string {
  if (ms === null || ms === undefined) return '—';
  return ms >= 1000 ? `${(ms / 1000).toFixed(2)}s` : `${Math.round(ms)}ms`;
}

function fmtTokens(tokens: number | null | undefined): string {
  if (tokens === null || tokens === undefined) return '—';
  return tokens >= 1000 ? `${(tokens / 1000).toFixed(1)}k` : String(tokens);
}

function dialPath(): string {
  return 'M18 72 A52 52 0 0 1 122 72';
}

function Dial({ value, idleLabel }: { value: number | null; idleLabel: string }) {
  const running = value !== null;
  const ticks = Array.from({ length: 13 }, (_, i) => i * 15);
  const offset = running ? 100 * (1 - Math.min(1, Math.max(0, value) / 60)) : 100;
  return (
    <svg className={`dial${running ? '' : ' off'}`} viewBox="0 0 140 84" aria-label="Decode speed">
      <path className="trk" d={dialPath()} />
      <path
        className="val"
        d={dialPath()}
        pathLength={100}
        strokeDasharray={100}
        strokeDashoffset={offset}
      />
      <g>
        {ticks.map((deg) => {
          const major = deg % 45 === 0;
          const a = (deg * Math.PI) / 180;
          const r2 = major ? 64 : 61;
          return (
            <line
              key={deg}
              className={major ? 'tk m' : 'tk'}
              x1={(70 + 58 * Math.cos(a)).toFixed(1)}
              y1={(72 - 58 * Math.sin(a)).toFixed(1)}
              x2={(70 + r2 * Math.cos(a)).toFixed(1)}
              y2={(72 - r2 * Math.sin(a)).toFixed(1)}
            />
          );
        })}
      </g>
      <text className="num" x="70" y="61" textAnchor="middle">
        {running ? value.toFixed(1) : '—'}
      </text>
      <text className="unit" x="70" y="75" textAnchor="middle">
        {running ? 'TOK/S' : idleLabel}
      </text>
      <text className="rl" x="15" y="82">
        0
      </text>
      <text className="rl" x="125" y="82" textAnchor="end">
        60
      </text>
    </svg>
  );
}

function Hwr({ pct, kind }: { pct: number; kind: 'a' | 'r' }) {
  return (
    <div className="hwr">
      <div className="base" />
      <div className={`fill${kind === 'r' ? ' r' : ''}`} style={{ width: `${pct}%` }} />
      {Array.from({ length: 13 }, (_, i) => (
        <div key={i} className={i % 3 === 0 ? 't m' : 't'} style={{ left: `${(i / 12) * 100}%` }} />
      ))}
    </div>
  );
}

function Sparkline({ values }: { values: number[] }) {
  const w = 320;
  const h = 90;
  if (values.length === 0) return null;
  const max = Math.max(...values, 60);
  const pts = values.map((v, i) => {
    const x = 2 + (i * (w - 4)) / Math.max(1, values.length - 1);
    const y = h - 10 - Math.max(4, Math.min(h - 22, (v / max) * (h - 22)));
    return [x, y] as const;
  });
  const line = pts.map(([x, y]) => `${x.toFixed(1)},${y.toFixed(1)}`).join(' ');
  const avg = values.reduce((a, b) => a + b, 0) / values.length;
  const avgY = h - 10 - Math.max(4, Math.min(h - 22, (avg / max) * (h - 22)));
  const last = pts[pts.length - 1];
  return (
    <svg className="spark60" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none">
      <line x1={2} y1={h - 8} x2={w - 2} y2={h - 8} stroke="#242628" strokeWidth={1} />
      <line x1={2} y1={avgY} x2={w - 2} y2={avgY} stroke="#3A3D40" strokeWidth={1} strokeDasharray="3 4" />
      <polyline points={line} fill="none" stroke="#F0A94A" strokeWidth={1.4} />
      <circle cx={last[0]} cy={last[1]} r={2} fill="#F0A94A" />
    </svg>
  );
}

function sourceColor(source: RequestRow['source']): string {
  if (source === 'local') return 'var(--local)';
  if (source === 'tailnet') return 'var(--remote)';
  return 'var(--warn)';
}

export default function Overview({ snapshot, lang, demoMode, onDemoMode, onStart, onStop, onGo, onCopy }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [engines, setEngines] = useState<EngineProbe[] | null>(null);
  const installProgress = useInstallProgressMap();
  const installStamp = `${installProgress.strata?.updated_at ?? 0}:${installProgress.llamacpp?.updated_at ?? 0}`;

  useEffect(() => {
    if (demoMode !== null) {
      setEngines([{ engine: 'strata', label: 'Strata', available: true, version: '0.2.34', detail: null, bin: 'strata' }]);
      return;
    }
    let alive = true;
    fetchEngines().then((list) => {
      if (alive) setEngines(list ?? []);
    });
    return () => {
      alive = false;
    };
  }, [demoMode, installStamp]);

  const readyEngines = (engines ?? []).filter((e) => e.available);
  const engineReady = readyEngines.length > 0;
  const shortVersion = (version: string | null): string => {
    if (!version) return '';
    const match = version.match(/\d+\.\d+(?:\.\d+)?/);
    return match ? ` ${match[0]}` : '';
  };
  const engineNames = readyEngines
    .map((e) => `${e.label}${shortVersion(e.version)}`)
    .join(' · ');
  const running = snapshot.state === 'available';
  const starting = ['preparing', 'starting', 'loading_model'].includes(snapshot.state);
  const stopping = snapshot.state === 'stopping';
  const unavailable = snapshot.state === 'unavailable';
  const first = snapshot.state === 'unprepared' || (!snapshot.model_path && snapshot.state !== 'available');
  const live = running ? snapshot.live : null;
  const res = running ? snapshot.resources : null;
  const remoteOn = running && snapshot.remote.state === 'on';
  const remoteDirect = snapshot.remote.mode === 'direct';
  const remotePort = snapshot.remote_base_url?.match(/:(\d+)\//)?.[1] ?? '8443';
  const lanFirewall = snapshot.lan_firewall;
  const lanBlocked = !!(
    snapshot.lan_base_url &&
    lanFirewall &&
    lanFirewall.firewall &&
    (lanFirewall.blocked || !lanFirewall.allowed)
  );
  const remoteAddrText = remoteOn
    ? snapshot.remote_base_url ?? ''
    : snapshot.remote.state === 'paused' || snapshot.state === 'stopped'
      ? t('addr.remotePaused')
      : t('addr.remoteOff');
  const remoteStateText = remoteOn
    ? remoteDirect
      ? t('foot.remoteOnDirect')
      : t('foot.remoteOn')
    : snapshot.remote.state === 'paused'
      ? t('foot.remotePaused')
      : snapshot.remote.state === 'unavailable'
        ? t('foot.remoteUnavailable')
        : t('foot.remoteOff');

  const startSecs = snapshot.start_elapsed_secs ?? 0;
  const startPhase = snapshot.start_message || (snapshot.state === 'preparing'
    ? t('svc.phasePreparing')
    : snapshot.state === 'loading_model'
      ? t('svc.phaseLoading')
      : t('svc.startingTitle'));
  const title = running
    ? t('svc.runningTitle')
    : unavailable
      ? t('svc.unavailableTitle')
      : stopping
        ? t('svc.stoppingTitle')
        : starting
          ? startPhase
          : first
            ? t('svc.notReady')
            : t('svc.stoppedTitle');
  const meta = running && snapshot.uptime_seconds !== null
    ? `RUNNING · ${fmtDuration(snapshot.uptime_seconds)}`
    : unavailable
      ? 'UNAVAILABLE'
      : stopping
        ? 'STOPPING'
        : starting
          ? `STARTING · ${startSecs}s`
          : first
            ? t('svc.firstMeta')
            : t('svc.stoppedMeta');

  const goLabel = running
    ? t('svc.goRunning')
    : unavailable
      ? t('svc.goStopped')
      : t('svc.goStopped');
  const altLabel = running ? t('svc.altRunning') : first ? t('svc.altFirst') : t('svc.altStopped');
  const primaryDisabled = starting || stopping;

  const sensPct = (v: number) => Math.max(0, Math.min(100, v));
  const memPct = res && res.memory_used_gb !== null && res.memory_total_gb
    ? (res.memory_used_gb / res.memory_total_gb) * 100
    : 0;

  return (
    <section className="screen" id="screen-overview">
      <div className="pagehead">
        <h1>{t('ov.title')}</h1>
        <span className="tag">STATION · 01</span>
        <span className="sub">
          {snapshot.host_name} · {snapshot.platform}
        </span>
        <div className="right">
          {demoMode !== null && (
            <>
              <span style={{ fontSize: 11, color: '#5E605C' }}>{t('ov.demo')}</span>
              <div className="seg mini">
                {(['first', 'stopped', 'running'] as const).map((m) => (
                  <button key={m} className={demoMode === m ? 'on' : ''} onClick={() => onDemoMode(m)}>
                    {t(m === 'first' ? 'state.first' : m === 'stopped' ? 'state.stopped' : 'state.running')}
                  </button>
                ))}
              </div>
            </>
          )}
          <button className="btn ghost" onClick={() => onGo('activity')}>
            {t('ov.logs')}
          </button>
          <button className="btn ghost" onClick={() => onGo('settings')}>
            {t('ov.settings')}
          </button>
        </div>
      </div>
      <div className="pagescroll">
      <div className="grid">
        <div className={`panel control${running ? ' running' : starting ? ' waiting' : ''}`}>
          <div className="ph">
            <h2>{t('card.service')}</h2>
            <span className="en">SERVICE</span>
            <div className="r">{snapshot.host_name}</div>
          </div>
          <div className="cbody">
            <div className="state">
              <Dial
                value={live?.decode_tps ?? null}
                idleLabel={first ? t('svc.startingUnit') : t('svc.stoppedUnit')}
              />
              <div className="info">
                <div className="stline">
                  <span className={`bigled${running ? '' : starting ? ' wait' : ' off'}`} />
                  <b>{title}</b>
                  <span className="r">{meta}</span>
                </div>
                <div className="meta">
                  {running && live ? (
                    <>
                      <span>
                        {t('svc.ttft')} <span className="num">{fmtMs(live.ttft_ms)}</span>
                      </span>
                      <span className="sep">|</span>
                      <span>
                        <span className="num">{live.slots_in_use ?? '—'}</span> / {live.slots_max ?? '—'} {t('svc.slots')}
                      </span>
                      <span className="sep">|</span>
                      <span>
                        <span className="num">{live.active_streams ?? '—'}</span> {t('svc.streams')}
                      </span>
                      <span className="sep">|</span>
                      <span>
                        <span className="num">{live.queue_length ?? '—'}</span> {t('svc.queue')}
                      </span>
                    </>
                  ) : unavailable ? (
                    <span>{snapshot.error || t('svc.unavailableHint')}</span>
                  ) : first ? (
                    <span>{snapshot.model_path ? t('svc.firstHint') : t('svc.firstNoModel')}</span>
                  ) : starting ? (
                    <span>{t('svc.startingHint', { secs: startSecs })}</span>
                  ) : (
                    <span>{t('svc.stoppedHint')}</span>
                  )}
                </div>
                <div className="modelrow">
                  <span>{t('svc.model')}</span>
                  <b>{snapshot.model_name || '—'}</b>
                  <span className={`pill ${snapshot.model_path ? 'on' : 'warn'}`} style={{ marginLeft: 6, fontSize: 10 }}>
                    {snapshot.model_path ? t('set.modelReady') : t('set.modelNotReady')}
                  </span>
                  <button className="chip" onClick={() => onGo('models')}>
                    {t('svc.switch')}
                  </button>
                </div>
                <div className="modelrow">
                  <span>{t('svc.engine')}</span>
                  <b>{engineReady ? engineNames : '—'}</b>
                  <span className={`pill ${engineReady ? 'on' : 'warn'}`} style={{ marginLeft: 6, fontSize: 10 }}>
                    {engineReady ? t('svc.engineReady') : t('svc.engineNotReady')}
                  </span>
                  <button className="chip" onClick={() => onGo('settings')}>
                    {t('svc.engineSwitch')}
                  </button>
                </div>
              </div>
            </div>
            <div className="keys">
              <button
                className="btn amber big"
                disabled={primaryDisabled}
                onClick={running ? () => onGo('board') : onStart}
              >
                {primaryDisabled ? t('power.starting') : goLabel}
              </button>
              <button className="btn ghost" disabled={stopping || starting} onClick={running ? onStop : () => onGo('models')}>
                {stopping ? t('svc.stoppingTitle') : altLabel}
              </button>
            </div>
          </div>
          <div className="addrbar">
            <div className={`addr${running ? ' live' : ''}`}>
              <span className="k">{t('addr.local')}</span>
              <code>{snapshot.local_base_url}</code>
              <CopyButton lang={lang} className="badge cpbadge" onClick={() => onCopy(snapshot.local_base_url)} />
            </div>
            {snapshot.lan_base_url && snapshot.lan_base_url !== snapshot.local_base_url && (
              <div className={`addr${running ? ' live' : ''}`}>
                <span className="k">{t('addr.lan')}</span>
                <code>{snapshot.lan_base_url}</code>
                <CopyButton lang={lang} className="badge cpbadge" onClick={() => onCopy(snapshot.lan_base_url ?? '')} />
              </div>
            )}
            {snapshot.lan_base_url_v6 && snapshot.lan_base_url_v6 !== snapshot.lan_base_url && (
              <div className={`addr${running ? ' live' : ''}`}>
                <span className="k">{t('addr.lanV6')}</span>
                <code>{snapshot.lan_base_url_v6}</code>
                <CopyButton lang={lang} className="badge cpbadge" onClick={() => onCopy(snapshot.lan_base_url_v6 ?? '')} />
              </div>
            )}
            <div className={`addr${remoteOn ? ' live' : ' off'}`}>
              <span className="k">{t('addr.remote')}</span>
              <code>{remoteAddrText}</code>
              {remoteOn && (
                <CopyButton lang={lang} className="badge cpbadge" onClick={() => onCopy(snapshot.remote_base_url ?? '')} />
              )}
            </div>
          </div>
          {lanBlocked && (
            <button type="button" className="lanwarn" onClick={() => onGo('connect')}>
              <span className="warnled" />
              {t('ov.lanBlocked')}
            </button>
          )}
          <div className="statusfoot">
            <span>
              {t('foot.key')} <b>{snapshot.api_key_required ? t('foot.required') : t('foot.nokey')}</b>
            </span>
            <span>
              <i className={`dot${remoteOn ? '' : ' off'}`} />
              {t('foot.remote')} <b>{remoteStateText}</b>
            </span>
            <span>
              {t('foot.pub')} <b>{snapshot.public_enabled ? t('foot.remoteOn') : t('foot.pubOff')}</b>
            </span>
            <span style={{ marginLeft: 'auto' }}>{t('foot.connectHint')}</span>
          </div>
        </div>

        <div className="panel" style={{ gridColumn: 'span 5' }}>
          <div className="ph">
            <h2>{t('card.res')}</h2>
            <span className="en">SENSORS</span>
            <div className="r">{t('sens.sample')}</div>
          </div>
          <div className="pb">
            <div className={`sens${res ? '' : ' off'}`} style={{ '--sens-empty': JSON.stringify(t('sens.empty')) } as CSSProperties}>
              <div className="sitem">
                <div className="k">{t('sens.gpu')}</div>
                <div className="v">
                  {res?.gpu_pct ?? '—'}
                  <span>%</span>
                </div>
                <Hwr pct={sensPct(res?.gpu_pct ?? 0)} kind="a" />
              </div>
              <div className="sitem">
                <div className="k">{t('sens.mem')}</div>
                <div className="v">
                  {res?.memory_used_gb ?? '—'}
                  <span>/ {res?.memory_total_gb ?? '—'} GB</span>
                </div>
                <Hwr pct={sensPct(memPct)} kind="r" />
              </div>
              <div className="sitem">
                <div className="k">{t('sens.slots')}</div>
                <div className="v">
                  {live?.slots_in_use ?? '—'}
                  <span>/ {live?.slots_max ?? '—'}</span>
                </div>
                <div className="slots4">
                  {Array.from({ length: live?.slots_max ?? 4 }, (_, i) => (
                    <i key={i} className={i < (live?.slots_in_use ?? 0) ? 'on' : ''} />
                  ))}
                </div>
              </div>
              <div className="sitem">
                <div className="k">{t('sens.ctx')}</div>
                <div className="v">
                  {res?.context_tokens !== null && res?.context_tokens !== undefined
                    ? (res.context_tokens / 1000).toFixed(1)
                    : '—'}
                  <span>k tok</span>
                </div>
                <div className="cap4">
                  <i
                    style={{
                      width: `${
                        res?.context_tokens && res.context_max
                          ? (res.context_tokens / res.context_max) * 100
                          : 0
                      }%`,
                    }}
                  />
                </div>
                <div className="rg">
                  <span>0</span>
                  <span>{res?.context_max ? `${Math.round(res.context_max / 1000)}k` : '—'}</span>
                </div>
              </div>
            </div>
            <div className="note">
              {running && live
                ? t('sens.noteRunning', {
                    tps: live.decode_tps !== null ? live.decode_tps.toFixed(1) : '—',
                    ttft: fmtMs(live.ttft_ms),
                    streams: live.active_streams ?? '—',
                  })
                : t('sens.noteIdle')}
            </div>
          </div>
        </div>

        <div className={`panel chain${running ? '' : ' off'}`} style={{ gridColumn: 'span 7' }}>
          <div className="ph">
            <h2>{t('card.path')}</h2>
            <span className="en">PATH</span>
            <div className="r">{running ? t('chain.pathOk') : t('chain.pathOff')}</div>
          </div>
          <div className="pb">
            <div className="node">
              <div className="t">{t('chain.client')}</div>
              <div className="m">codex / claude / curl</div>
              <div className="ledline">
                <i className="on" />
                <i className="on" />
                <i />
              </div>
            </div>
            <div className="link">→</div>
            <div className="node">
              <div className="t">FineGateway</div>
              <div className="m">127.0.0.1:{snapshot.local_base_url.split(':')[2]?.split('/')[0] ?? '18400'}</div>
              <div className="ledline">
                <i className="on" />
                <i className="on" />
                <i className="on" />
                <i className="on" />
              </div>
            </div>
            <div className="link">→</div>
            <div className="node">
              <div className="t">Strata</div>
              <div className="m">127.0.0.1</div>
              <div className="ledline">
                <i className="on" />
                <i className="on" />
                <i className="on" />
              </div>
            </div>
            <div className="link">→</div>
            <div className="node">
              <div className="t">Engine</div>
              <div className="m">
                {readyEngines.length > 0
                  ? `${readyEngines[0].label}${shortVersion(readyEngines[0].version)}`
                  : '—'}
              </div>
              <div className="ledline">
                <i className="on" />
                <i className="on" />
                <i className="on" />
                <i className="on" />
                <i className="on" />
              </div>
            </div>
            <div className="link remote">⇢</div>
            <div className="node remote">
              <div className="t">Tailscale</div>
              <div className="m">
                {running && snapshot.remote.state === 'on'
                  ? remoteDirect
                    ? t('chain.tsDirect')
                    : t('chain.tsOn', { port: remotePort })
                  : t('chain.tsOff')}
              </div>
              <div className="ledline">
                <i className={(remoteOn ? 'on' : '') as string} />
                <i className={remoteOn ? 'on' : ''} />
              </div>
            </div>
          </div>
        </div>

        <div className={`panel livecard${running ? '' : ' off'}`} style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('card.live')}</h2>
            <span className="en">LIVE</span>
            <div className="r">{t('live.window')}</div>
          </div>
          <div className="pb">
            <div className="chart60" style={{ opacity: running ? 1 : snapshot.state === 'stopped' ? 0.4 : 1 }}>
              <div className="hd">
                <b>{t('live.rate')}</b>
                <span>tok/s</span>
                {live?.peak !== null && live?.avg !== null && live?.peak !== undefined && live?.avg !== undefined && (
                  <span className="r">{t('live.peak', { peak: live.peak.toFixed(1), avg: live.avg.toFixed(1) })}</span>
                )}
              </div>
              <div className="sparkwrap">{live && <Sparkline values={live.spark} />}</div>
              <div className="empty">{t('live.empty')}</div>
              <div className="hd" style={{ marginTop: 2 }}>
                <span>{t('live.ago')}</span>
                <span style={{ marginLeft: 'auto' }}>{t('live.now')}</span>
              </div>
            </div>
            <div className="latest">
              <div className="hd">
                <b>{t('live.recent')}</b>
                <span>{t('live.nobody')}</span>
                <span className="r">{t('live.count', { n: snapshot.recent_requests.length })}</span>
              </div>
              {snapshot.recent_requests.length === 0 ? (
                <div style={{ padding: '16px 0', textAlign: 'center', color: '#6B6E69', fontSize: 12 }}>
                  {t('live.firstEmpty')}
                </div>
              ) : (
                snapshot.recent_requests.slice(0, 3).map((r) => (
                  <div className="lrow" key={r.request_id}>
                    <span className="t">{r.at}</span>
                    <span className="src">
                      <i style={{ background: sourceColor(r.source) }} />
                      {t(r.source === 'local' ? 'src.local' : r.source === 'tailnet' ? 'src.tailnet' : 'src.public')}
                    </span>
                    <span className="ep">{r.endpoint}</span>
                    <span className={`code${r.status >= 400 ? ' e' : ''}`}>{r.status}</span>
                    <span className="rt">
                      {fmtMs(r.duration_ms)} · {t('svc.ttft')} {fmtMs(r.ttft_ms)}
                    </span>
                    <span className="tk">
                      {fmtTokens(r.prompt_tokens)} / {fmtTokens(r.completion_tokens)}
                      {r.estimated ? ` ${t('live.estimated')}` : ''}
                    </span>
                  </div>
                ))
              )}
            </div>
          </div>
        </div>
      </div>
      </div>
    </section>
  );
}
