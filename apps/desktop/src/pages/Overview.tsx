import { useEffect, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import { fetchEngines, fetchModels, selectModel, type EngineProbe } from '../api';
import { fetchMediaSnapshot, type MediaSnapshot } from '../mediaApi';
import { useInstallProgressMap } from '../InstallProgress';
import ConfirmDialog from '../ConfirmDialog';
import CopyButton from '../CopyButton';
import Select from '../Select';
import type { Domain, Lang, Page, ServiceSnapshot } from '../types';

interface LocalModelOption {
  id: string;
  name: string;
  ready: boolean;
  launchable: boolean;
}

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  domain: Domain;
  onDomain: (d: Domain) => void;
  demoMode: 'first' | 'stopped' | 'running' | null;
  switching: boolean;
  onDemoMode: (m: 'first' | 'stopped' | 'running') => void;
  onStart: () => void;
  onStop: () => void;
  onGo: (page: Page) => void;
  onCopy: (value: string) => void;
  onToast: (message: string) => void;
  onSnapshot: (snapshot: ServiceSnapshot) => void;
}

function fmtDuration(seconds: number): string {
  const h = Math.floor(seconds / 3600);
  const m = Math.floor((seconds % 3600) / 60);
  return h > 0 ? `${h}h ${m}m` : `${m}m`;
}

function Gauge({ value, peakLabel, idleLabel }: { value: number | null; peakLabel: string; idleLabel: string }) {
  const running = value !== null;
  const pct = running ? Math.max(0, Math.min(1, value / 60)) : 0;
  const ticks = Array.from({ length: 11 }, (_, i) => 180 - i * 18);
  return (
    <svg className="ov-gauge-svg" viewBox="0 0 160 100" aria-label="Decode speed">
      <path d="M20 86 A60 60 0 0 1 140 86" fill="none" stroke="#26292C" strokeWidth="10" strokeLinecap="round" />
      {running && (
        <path
          d="M20 86 A60 60 0 0 1 140 86"
          fill="none"
          stroke="#F5A83E"
          strokeWidth="10"
          strokeLinecap="round"
          pathLength={100}
          strokeDasharray={100}
          strokeDashoffset={100 - pct * 100}
        />
      )}
      <g fill="none" stroke="#B9B7AD" strokeLinecap="round">
        {ticks.map((deg) => {
          const major = deg % 90 === 0;
          const a = (deg * Math.PI) / 180;
          const rin = major ? 54 : 58;
          const rout = major ? 65 : 62;
          return (
            <line
              key={deg}
              x1={(80 + rout * Math.cos(a)).toFixed(1)}
              y1={(86 - rout * Math.sin(a)).toFixed(1)}
              x2={(80 + rin * Math.cos(a)).toFixed(1)}
              y2={(86 - rin * Math.sin(a)).toFixed(1)}
              strokeWidth={major ? 2 : 1.2}
              strokeOpacity={major ? 0.9 : 0.38}
            />
          );
        })}
      </g>
      <text x="13" y="98" fontSize="10" fill="#A2A7A9" fontFamily="Consolas,Cascadia Mono,monospace">0</text>
      <text x="147" y="98" fontSize="10" fill="#A2A7A9" fontFamily="Consolas,Cascadia Mono,monospace" textAnchor="end">60</text>
      {running ? (
        <>
          <text x="80" y="75" textAnchor="middle" fontFamily="Consolas,Cascadia Mono,monospace" fontSize="25" fontWeight="600" fill="#F7F2E7">
            {value.toFixed(1)}
          </text>
          <text x="80" y="89" textAnchor="middle" fontFamily="Consolas,Cascadia Mono,monospace" fontSize="10" fill="#B5BAB6">
            {peakLabel}
          </text>
        </>
      ) : (
        <>
          <rect x="70" y="78" width="20" height="3" fill="#8A8C86" />
          <text x="80" y="93" textAnchor="middle" fontFamily="Microsoft YaHei,PingFang SC,sans-serif" fontSize="11" letterSpacing="1" fill="#B5BAB6">
            {idleLabel}
          </text>
        </>
      )}
    </svg>
  );
}

function Spark({ values }: { values: number[] }) {
  const w = 300;
  const h = 90;
  const max = Math.max(...values, 60);
  const pts = values.map((v, i) => {
    const x = (i * w) / Math.max(1, values.length - 1);
    const y = h - 8 - Math.max(4, Math.min(h - 20, (v / max) * (h - 20)));
    return `${x.toFixed(1)},${y.toFixed(1)}`;
  });
  const line = pts.length > 1 ? pts.join(' ') : `0,${h - 24} ${w},${h - 24}`;
  const last = values.length > 0
    ? pts[pts.length - 1].split(',').map(Number)
    : [w, h - 24];
  return (
    <svg className="ov-spark" viewBox={`0 0 ${w} ${h}`} preserveAspectRatio="none" aria-hidden="true">
      <g stroke="#22262A" strokeWidth="1">
        <path d={`M0 24H${w}M0 56H${w}`} />
      </g>
      <polyline points={`${line} ${w},${h} 0,${h}`} fill="#F5A83E" fillOpacity="0.14" stroke="none" />
      <polyline points={line} fill="none" stroke="#F5A83E" strokeWidth="2" />
      {values.length > 0 && <circle cx={last[0]} cy={last[1]} r="2.4" fill="#F5A83E" />}
    </svg>
  );
}

function FlowNode({ title, sub, warn, icon }: { title: string; sub: string; warn?: boolean; icon: string }) {
  return (
    <div className={`ov-node${warn ? ' warn' : ''}`}>
      <div className="ov-node-top">
        <span className={`ov-ico${warn ? ' warn' : ' ok'}`}>
          <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
            {icon === 'cube' && <><path d="M10 2.6 17 6.3v7.4L10 17.4 3 13.7V6.3z" /><path d="M3 6.3l7 3.8 7-3.8M10 10.1v7.3" /></>}
            {icon === 'chip' && <><rect x="5.4" y="5.4" width="9.2" height="9.2" /><path d="M8 2.8v2.6M12 2.8v2.6M8 14.6v2.6M12 14.6v2.6M2.8 8h2.6M2.8 12h2.6M14.6 8h2.6M14.6 12h2.6" /></>}
            {icon === 'api' && <><circle cx="10" cy="10" r="1.8" /><path d="M6.4 6.4a5.1 5.1 0 0 0 0 7.2M13.6 6.4a5.1 5.1 0 0 1 0 7.2M3.7 3.7a8.9 8.9 0 0 0 0 12.6M16.3 3.7a8.9 8.9 0 0 1 0 12.6" /></>}
            {icon === 'globe' && <><circle cx="10" cy="10" r="6.4" /><path d="M3.6 10h12.8M10 3.6c2.6 2.1 2.6 10.7 0 12.8M10 3.6c-2.6 2.1-2.6 10.7 0 12.8" /></>}
            {icon === 'film' && <><rect x="2.6" y="4.4" width="14.8" height="11.2" /><path d="M7.2 4.4v11.2M12.8 4.4v11.2M2.6 8h4.6M2.6 12h4.6M12.8 8h4.6M12.8 12h4.6" /></>}
          </svg>
        </span>
        <div>
          <div className="ov-node-ttl">{title}</div>
          <div className="ov-node-sub">{sub}</div>
        </div>
      </div>
    </div>
  );
}

function FlowLink() {
  return (
    <div className="ov-link">
      <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
        <path d="M3.5 10h13M11.8 5.3L16.5 10l-4.7 4.7" />
      </svg>
    </div>
  );
}

export default function Overview({ snapshot, lang, domain, onDomain, demoMode, switching, onDemoMode, onStart, onStop, onGo, onCopy, onToast, onSnapshot }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [engines, setEngines] = useState<EngineProbe[] | null>(null);
  const [media, setMedia] = useState<MediaSnapshot | null>(null);
  const [models, setModels] = useState<LocalModelOption[]>([]);
  const [modelSelecting, setModelSelecting] = useState(false);
  const [switchTarget, setSwitchTarget] = useState<LocalModelOption | null>(null);
  const installProgress = useInstallProgressMap();
  const installStamp = `${installProgress.strata?.updated_at ?? 0}:${installProgress.llamacpp?.updated_at ?? 0}`;
  const demo = demoMode !== null;

  useEffect(() => {
    if (demo) {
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
  }, [demo, installStamp, snapshot.state]);

  useEffect(() => {
    if (demo) {
      setModels([]);
      return;
    }
    let alive = true;
    const load = () => {
      fetchModels().then((data) => {
        if (alive && data) {
          setModels(data.models.filter((m) => m.ready && m.launchable).map((m) => ({ id: m.id, name: m.name, ready: m.ready, launchable: m.launchable })));
        }
      });
    };
    load();
    const timer = window.setInterval(load, 4000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [demo, installStamp]);

  const applyModel = async (model: LocalModelOption) => {
    setModelSelecting(true);
    const res = await selectModel(model.id);
    setModelSelecting(false);
    if (res.ok) {
      if (res.data) onSnapshot(res.data);
      setSwitchTarget(null);
      onToast(t('mod.selectedToast', { name: model.name }));
    } else {
      onToast(`${t('mod.selectFailed')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const chooseModel = (id: string) => {
    if (demo || modelSelecting) return;
    const model = models.find((m) => m.id === id);
    if (!model || model.id === snapshot.model_path) return;
    if (snapshot.state === 'available' || (snapshot.live?.active_streams ?? 0) > 0) {
      setSwitchTarget(model);
    } else {
      applyModel(model);
    }
  };


  useEffect(() => {
    if (demo) {
      setMedia(null);
      return;
    }
    let alive = true;
    fetchMediaSnapshot().then((m) => {
      if (alive) setMedia(m);
    });
    return () => {
      alive = false;
    };
  }, [demo, installStamp, snapshot.state]);

  const readyEngines = (engines ?? []).filter((e) => e.available);
  const engineReady = readyEngines.length > 0;
  const engineNames = readyEngines.map((e) => e.label).join(' · ');
  const running = snapshot.state === 'available';
  const starting = ['preparing', 'starting', 'loading_model'].includes(snapshot.state);
  const stopping = snapshot.state === 'stopping';
  const unavailable = snapshot.state === 'unavailable';
  const first = snapshot.state === 'unprepared' || (!snapshot.model_path && snapshot.state !== 'available');
  const live = running ? snapshot.live : null;
  const modelLoaded = running;
  const localPort = snapshot.local_base_url.split(':')[2]?.split('/')[0] ?? '18400';

  const viewInfo = demo
    ? { envOk: true, engineReady: true, ffmpegReady: true, modelsReady: true, readyNow: true, installed: 3, total: 3, queued: 2, running: 0, engineLabel: 'tela 0.5.25' }
    : {
        envOk: media?.readiness.env_ok ?? false,
        engineReady: media?.readiness.engine_ready ?? false,
        ffmpegReady: media?.readiness.ffmpeg_ready ?? false,
        modelsReady: media?.readiness.models_ready ?? false,
        readyNow: media?.readiness.ready ?? false,
        installed: media?.readiness.installed_models ?? 0,
        total: media?.readiness.total_models ?? 0,
        queued: media?.counts.queued ?? 0,
        running: media?.counts.running ?? 0,
        engineLabel: media?.engine.version ? `tela ${media.engine.version}` : 'tela',
      };

  const gpu = snapshot.gpu?.gpus?.[0];
  const gpuKnown = !!gpu && gpu.vram_total_mb > 0;
  const gpuUsed = gpu ? gpu.vram_used_mb / 1024 : 0;
  const gpuTotal = gpuKnown ? (gpu!.vram_total_mb / 1024) : 16;
  const gpuPct = gpuTotal > 0 ? Math.min(100, Math.round((gpuUsed / gpuTotal) * 100)) : 0;

  const langDomain = domain === 'lang';
  const owner: Domain | null = running ? 'lang' : viewInfo.running > 0 ? 'view' : null;
  const active = owner === domain;
  const gpuChip = owner !== null && owner !== domain
    ? { label: t('launch.gpuHeld'), ok: false }
    : { label: t('launch.gpu'), ok: !starting };
  const gaugeValue = langDomain && running ? live?.decode_tps ?? null : null;
  const idleLabel = t('ov.idle');

  const title = switching
    ? t('switch.title')
    : langDomain
      ? running
        ? t('launch.langRunning')
        : unavailable
          ? t('svc.unavailableTitle')
          : stopping
            ? t('svc.stoppingTitle')
            : starting
              ? snapshot.start_message || t('svc.startingTitle')
              : first
                ? t('svc.notReady')
                : t('launch.langReady')
      : viewInfo.running > 0
        ? t('launch.viewRunning')
        : running
          ? t('launch.viewIdle')
          : viewInfo.readyNow
            ? t('launch.viewReady')
            : t('ov.viewNotReady');

  const meta = switching
    ? t('switch.meta')
    : running && !langDomain
    ? 'WAITING FOR GPU 0'
    : running && langDomain
      ? snapshot.uptime_seconds !== null
        ? `RUNNING · ${fmtDuration(snapshot.uptime_seconds)}`
        : 'RUNNING'
      : viewInfo.running > 0 && !langDomain
        ? 'RUNNING'
        : unavailable
          ? 'UNAVAILABLE'
          : stopping
            ? 'STOPPING'
            : starting
              ? `STARTING · ${snapshot.start_elapsed_secs ?? 0}s`
              : langDomain
                ? snapshot.model_path
                  ? 'READY'
                  : 'SETUP'
                : viewInfo.readyNow
                  ? 'READY'
                  : 'SETUP';

  const desc = switching ? (
    <>{t('switch.hint')}</>
  ) : langDomain ? (
    <>
      {snapshot.model_name || '—'} · {engineReady ? engineNames : '—'} · {running ? t('ov.usingGpu') : t('ov.queuing')}
    </>
  ) : (
    <>
      {viewInfo.engineLabel} · FFmpeg · {viewInfo.running > 0
        ? t('other.tasksRunning', { n: viewInfo.running })
        : running
          ? `${t('launch.modelsUnloaded')} · ${viewInfo.queued > 0 ? t('other.tasksQueued', { n: viewInfo.queued }) : t('other.langUnloaded')}`
          : viewInfo.modelsReady
            ? t('other.viewReady', { done: viewInfo.installed, total: viewInfo.total })
            : t('ov.modelsMissing')}
    </>
  );

  const openSettings = (tab: 'lang' | 'view' | 'general') => {
    try { localStorage.setItem('finestar.settingsTab', tab); } catch {}
    onGo('settings');
  };
  const remoteOn = snapshot.remote.state === 'on';
  const remoteEnabled = snapshot.remote.enabled;
  const remoteChip = {
    label: remoteOn
      ? t('launch.remoteOn')
      : !remoteEnabled
        ? t('launch.remoteOff')
        : snapshot.remote.state === 'unavailable'
          ? t('launch.remoteUnavailable')
          : t('launch.remotePaused'),
    ok: remoteEnabled && snapshot.remote.state !== 'unavailable',
    go: () => onGo('remote'),
  };
  const chips = langDomain
    ? [
        { label: t('launch.env'), ok: engineReady, go: () => openSettings('lang') },
        { ...gpuChip, go: () => openSettings('general') },
        { label: t('launch.model'), ok: !!snapshot.model_path, go: () => goModels() },
        { label: t('launch.port'), ok: !!snapshot.local_base_url, go: () => openSettings('general') },
        remoteChip,
      ]
    : [
        { label: t('launch.env'), ok: viewInfo.envOk, go: () => openSettings('view') },
        { label: t('launch.model'), ok: viewInfo.modelsReady, go: () => goModels() },
        { ...gpuChip, go: () => openSettings('general') },
        { label: t('launch.port'), ok: !!snapshot.local_base_url, go: () => openSettings('general') },
        remoteChip,
      ];

  const primaryDisabled = switching || (langDomain && (starting || stopping));
  const firstRun = langDomain && !running && !starting && !stopping && !snapshot.model_path;
  const ctaLabel = switching
    ? t('top.switching')
    : firstRun
      ? t('svc.goFirst')
      : langDomain
        ? running
          ? t('launch.stopLang')
          : t('launch.startLang')
        : running
          ? t('launch.stopView')
          : t('launch.startView');
  const ctaStart = !switching && !firstRun && !running && !stopping;
  const ctaHint = switching
    ? t('switch.hint')
    : firstRun
      ? t('svc.firstHint')
      : langDomain
        ? running
          ? t('launch.runningHint')
          : t('launch.chainHint')
        : running
          ? t('ov.viewHoldHint')
          : t('launch.chainHint');
  const goModels = () => {
    try { localStorage.setItem('finestar.modelsTab', langDomain ? 'llm' : 'media'); } catch {}
    onGo('models');
  };

  const onCta = () => {
    if (firstRun) {
      goModels();
    } else if (langDomain) {
      if (running) onStop();
      else onStart();
    } else if (running) {
      onStop();
    } else {
      onGo(viewInfo.modelsReady ? 'activity' : 'models');
    }
  };

  const currentModelId = models.find(
    (m) => m.id === snapshot.model_path || (!!snapshot.model_name && m.name === snapshot.model_name),
  )?.id ?? '';
  const modelOptions = [
    ...(currentModelId === '' && snapshot.model_name ? [{ value: '', label: snapshot.model_name }] : []),
    ...models.map((m) => ({ value: m.id, label: m.name })),
  ].filter((o, i, arr) => arr.findIndex((x) => x.value === o.value || x.label === o.label) === i);

  const addrRows = [
    { key: 'local', label: t('ov.addrLocal'), url: running ? snapshot.local_base_url : null },
    { key: 'lan', label: t('ov.addrLan'), url: running ? snapshot.lan_base_url : null },
    { key: 'remote', label: t('ov.addrRemote'), url: running && snapshot.remote.state === 'on' ? snapshot.remote_base_url : null },
  ];

  const viewOther = !langDomain;
  const otherRunning = viewOther ? running : viewInfo.running > 0;
  const otherPill = otherRunning ? t('other.using') : t('other.wait');
  const otherDesc = viewOther
    ? running
      ? t('other.langRunning', { tps: live?.decode_tps !== null && live?.decode_tps !== undefined ? live.decode_tps.toFixed(1) : '0', n: live?.active_streams ?? 0 })
      : t('other.langUnloaded')
    : viewInfo.running > 0
      ? `${t('other.tasksRunning', { n: viewInfo.running })} · ${viewInfo.modelsReady ? t('other.viewReady', { done: viewInfo.installed, total: viewInfo.total }) : t('other.noModels')}`
      : viewInfo.queued > 0
        ? `${viewInfo.modelsReady ? t('other.viewReady', { done: viewInfo.installed, total: viewInfo.total }) : t('other.noModels')} · ${t('other.tasksQueued', { n: viewInfo.queued })}`
        : viewInfo.modelsReady
          ? t('other.viewReady', { done: viewInfo.installed, total: viewInfo.total })
          : t('other.noModels');

  return (
    <>
    <section className="screen" id="screen-overview">
      <div className="pagehead">
        <h1>{t('ov.title')}</h1>
        <span className="tag">STATION · 01</span>
        <span className="sub">
          {snapshot.host_name} · {snapshot.platform} · {langDomain ? t('domain.lang') : t('domain.view')} · {t('domain.mutex')}
        </span>
        <div className="right">
          {demoMode !== null && (
            <>
              <span className="small muted">{t('ov.demo')}</span>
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
          <div className="panel ov-launch">
            <div className="ov-gauge-wrap">
              <Gauge
                value={gaugeValue}
                peakLabel={live?.peak !== null && live?.peak !== undefined ? t('ov.gaugePeak', { v: live.peak.toFixed(1) }) : 'tok/s'}
                idleLabel={idleLabel}
              />
              <div className="ov-gauge-stats">
                <span>
                  <b>{live?.avg !== null && live?.avg !== undefined ? live.avg.toFixed(1) : '—'}</b>
                  {t('ov.gaugeAvg')}
                </span>
                <span>
                  <b>{live?.active_streams ?? '—'}</b>
                  {t('ov.gaugeStreams')}
                </span>
                <span>
                  <b>{live?.queue_length ?? '—'}</b>
                  {t('ov.gaugeQueue')}
                </span>
              </div>
            </div>

            <div className="ov-mid">
              <div className="ov-kicker">{t('launch.kicker')}</div>
              <div className="ov-st">
                <span className={`ov-led${active ? '' : ' off'}`} />
                <b>{title}</b>
                <span className="ov-meta">{meta}</span>
              </div>
              <div className="ov-desc">{desc}</div>
              {langDomain && !demo && models.length > 0 && (
                <div className="ov-model-select">
                  <label>{t('ov.modelSelect')}</label>
                  <Select
                    ariaLabel={t('ov.modelSelect')}
                    value={currentModelId}
                    options={modelOptions}
                    onChange={(v) => {
                      if (v) chooseModel(v);
                    }}
                  />
                  <button
                    type="button"
                    className="copyic ov-model-copy"
                    title={t('ov.modelCopy')}
                    aria-label={t('ov.modelCopy')}
                    disabled={!snapshot.model_name && !snapshot.model_path}
                    onClick={() => onCopy(snapshot.model_name || snapshot.model_path || '')}
                  >
                    <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" aria-hidden="true">
                      <rect x="5.2" y="5.2" width="8.2" height="8.2" />
                      <path d="M10.8 5.2V2.6H2.6v8.2h2.6" />
                    </svg>
                  </button>
                  <span className="ov-model-hint">{t('ov.modelSelectHint')}</span>
                </div>
              )}
              <div className="ov-chips">
                {chips.map((c) => (
                  <button key={c.label} type="button" className={`ov-chip${c.ok ? ' ok' : ' warn'}`} onClick={c.go}>
                    {c.ok ? '✓ ' : '! '}
                    {c.label}
                  </button>
                ))}
              </div>
            </div>

            <div className="ov-acts">
              <button className={`btn ${running ? 'err' : 'amber'} big`} disabled={primaryDisabled} onClick={onCta}>
                {ctaStart && (
                  <svg viewBox="0 0 20 20" fill="currentColor" aria-hidden="true">
                    <path d="M11.6 1.8 4.2 11h4.5l-1.2 7.2L15.8 9h-4.6l.4-7.2z" />
                  </svg>
                )}
                {ctaLabel}
              </button>
              <button className="btn ghost" onClick={() => onGo('connect')}>
                {t('ov.api')}
              </button>
              <div className="ov-hint">{ctaHint}</div>
            </div>
          </div>

          <div className="panel" style={{ gridColumn: 'span 12' }}>
            <div className="ph">
              <h2>{t('ov.addrTitle')}</h2>
              <span className="en">ENDPOINTS</span>
              <div className="r">{running ? 'RUNNING' : 'STOPPED'}</div>
            </div>
            <div className="ov-addrs">
              {addrRows.map((row) => (
                <div className="ov-addr" key={row.key}>
                  <span className="k">{row.label}</span>
                  {row.url ? (
                    <>
                      <span className="v" title={row.url}>{row.url}</span>
                      <CopyButton lang={lang} onClick={() => onCopy(row.url ?? '')} />
                    </>
                  ) : (
                    <span className="v off">
                      {!running ? t('ov.addrStopped') : row.key === 'remote' ? t('ov.addrRemoteOff') : '—'}
                    </span>
                  )}
                </div>
              ))}
            </div>
          </div>

          <div className="panel" style={{ gridColumn: 'span 12' }}>
            <div className="ph">
              <h2>{t('pipe.title')}</h2>
              <span className="en">PIPELINE</span>
              <div className="r">{langDomain ? t('pipe.lang') : t('pipe.view')}</div>
            </div>
            <div className="ov-flow">
              {langDomain ? (
                <>
                  <FlowNode
                    icon="cube"
                    title={t('pipe.model')}
                    sub={`${snapshot.model_name || '—'} · ${modelLoaded ? t('pipe.loaded') : t('pipe.unloaded')}`}
                    warn={!modelLoaded}
                  />
                  <FlowLink />
                  <FlowNode icon="chip" title="Strata" sub={engineReady ? `${engineNames} · ${t('pipe.ready')}` : '—'} warn={!engineReady} />
                  <FlowLink />
                  <FlowNode icon="api" title={t('pipe.gateway')} sub={`127.0.0.1:${localPort}`} warn={!running} />
                  <FlowLink />
                  <FlowNode
                    icon="globe"
                    title={t('pipe.remote')}
                    sub={
                      snapshot.remote.state === 'on'
                        ? t('pipe.ready')
                        : snapshot.remote.enabled
                          ? snapshot.remote.state === 'unavailable'
                            ? t('rem.stateUnavailable')
                            : t('rem.statePaused')
                          : t('pipe.off')
                    }
                    warn={snapshot.remote.state !== 'on'}
                  />
                </>
              ) : (
                <>
                  <FlowNode icon="chip" title={t('pipe.engine')} sub={`${viewInfo.engineLabel} · ${viewInfo.engineReady ? t('pipe.ready') : '—'}`} warn={!viewInfo.engineReady} />
                  <FlowLink />
                  <FlowNode icon="film" title={t('pipe.ffmpeg')} sub={viewInfo.ffmpegReady ? t('pipe.ready') : '—'} warn={!viewInfo.ffmpegReady} />
                  <FlowLink />
                  <FlowNode
                    icon="cube"
                    title={t('pipe.model')}
                    sub={`${viewInfo.installed}/${viewInfo.total} ${t('pipe.installed')} · ${viewInfo.running > 0 ? t('pipe.loaded') : t('pipe.unloaded')}`}
                    warn={!viewInfo.modelsReady}
                  />
                  <FlowLink />
                  <FlowNode icon="api" title={t('pipe.api')} sub={viewInfo.readyNow ? t('pipe.callable') : '—'} warn={!viewInfo.readyNow} />
                </>
              )}
            </div>
          </div>

          <div className="panel" style={{ gridColumn: 'span 4' }}>
            <div className="ph">
              <h2>{t('card.throughput')}</h2>
              <span className="en">TOK/S · 60S</span>
              <div className="r">{t('other.lang')}</div>
            </div>
            <div className="ov-chart">
              <Spark values={live?.spark ?? []} />
            </div>
            <div className="xlab" style={{ margin: '0 12px 8px' }}>
              <span>{t('ov.ago60')}</span>
              <span>{t('ov.ago30')}</span>
              <span>{t('ov.now')}</span>
            </div>
          </div>

          <div className="panel" style={{ gridColumn: 'span 4' }}>
            <div className="ph">
              <h2>{t('card.vram')}</h2>
              <span className="en">GPU 0</span>
              <div className="r">
                {gpuKnown ? `${gpuUsed.toFixed(1)} / ${gpuTotal.toFixed(0)} GB` : t('ov.gpuUnknown')}
              </div>
            </div>
            <div className="ov-gpu-num">
              <b>{gpuKnown ? gpuUsed.toFixed(1) : '—'}</b>
              <span>/ {gpuTotal.toFixed(0)} GB</span>
            </div>
            <div className="ov-gpu-bar">
              <i style={{ width: `${gpuKnown ? gpuPct : 0}%`, background: owner === 'lang' ? '#F5A83E' : '#49C6B6' }} />
              <i style={{ width: `${gpuKnown ? 100 - gpuPct : 100}%`, background: '#222528' }} />
            </div>
            <div className="ov-mini">
              <span>
                <b>{gpuKnown ? (gpuTotal - gpuUsed).toFixed(1) : '—'}</b> GB {t('ov.free')}
              </span>
              <span>{owner === 'lang' ? t('other.lang') : owner === 'view' ? t('other.view') : langDomain ? t('other.lang') : t('other.view')}</span>
            </div>
          </div>

          <div className="panel" style={{ gridColumn: 'span 4' }}>
            <div className="ph">
              <h2>{t('card.other')}</h2>
              <span className="en">OTHER SERVICE</span>
              <div className="r">{t('ov.sharedGpu')}</div>
            </div>
            <div className="ov-other">
              <span className={`ov-ico ${viewOther ? 'amber' : 'teal'}`}>
                <svg viewBox="0 0 20 20" fill="none" stroke="currentColor" strokeWidth="1.4">
                  {viewOther ? <><path d="M3 4.8h14v8.8H9.2L5 16.4v-2.8H3z" /><path d="M6.6 8.3h6.8M6.6 11h4.2" /></> : <><rect x="2.4" y="4.4" width="15.2" height="11.2" /><path d="M8.1 7.3l4.6 2.7-4.6 2.7z" fill="currentColor" stroke="none" /></>}
                </svg>
              </span>
              <span className="ov-other-nm">
                <b>{viewOther ? t('other.lang') : t('other.view')}</b>
                <span>{viewOther ? 'LLM SERVICE' : 'MEDIA API'}</span>
              </span>
              <span className={`pill${otherRunning ? (viewOther ? ' warn' : ' on') : ''}`}>{otherPill}</span>
            </div>
            <div className="ov-other-foot">
              <span>{otherDesc}</span>
              <button
                className="btn ghost xs"
                onClick={() => (viewOther ? onDomain('lang') : viewInfo.modelsReady ? onDomain('view') : goModels())}
              >
                {viewOther ? t('other.switchLang') : viewInfo.modelsReady ? t('other.switchView') : t('nav.models')}
              </button>
            </div>
          </div>
        </div>
      </div>
    </section>
    {switchTarget && (
      <ConfirmDialog
        lang={lang}
        title={t('dlg.switchModel.title', { model: switchTarget.name })}
        body={t('dlg.switchModel.body', { n: snapshot.live?.active_streams ?? 0 })}
        onClose={() => setSwitchTarget(null)}
        actions={[
          { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setSwitchTarget(null) },
          { label: t('dlg.switchModel.confirm'), kind: 'amber', disabled: modelSelecting, onClick: () => applyModel(switchTarget) },
        ]}
      />
    )}
    </>
  );
}



