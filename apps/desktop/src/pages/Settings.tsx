import { useEffect, useRef, useState } from 'react';
import { translate, type I18nKey } from '../i18n';
import {
  applyAppUpdate,
  checkAppUpdate,
  cleanStorage,
  clearLogs,
  fetchAccel,
  fetchConfig,
  fetchEngines,
  fetchRuntimeInfo,
  fetchStorage,
  fetchStrata,
  fetchTailscale,
  fetchUpdates,
  installEngine,
  installStrata as installStrataApi,
  installTailscale,
  openStoragePath,
  pickFile,
  pickFolder,
  postAction,
  rollbackRuntime,
  rotateApiKey,
  saveConfig,
  setAutostart,
  showApiKey,
  testProxy,
  type AccelInfo,
  type AppConfig,
  type AppUpdateInfo,
  type EngineProbe,
  type ProxyTestResult,
  type RuntimeInfo,
  type StorageInfo,
  type StrataProbe,
  type TailscaleStatus,
  type UpdatesInfo,
} from '../api';
import InstallProgressBar, { isInstallActive, refreshInstallProgress, useInstallProgressMap } from '../InstallProgress';
import {
  fetchMediaSnapshot,
  installMediaEngine,
  installMediaFfmpeg,
  probeEngine,
  runDoctor,
  type MediaSnapshot,
} from '../mediaApi';
import CopyButton from '../CopyButton';
import ConfirmDialog from '../ConfirmDialog';
import Select from '../Select';
import { useEngineInstallPrompt } from '../useEngineInstallPrompt';
import type { Domain, Lang, Page, ServiceSnapshot } from '../types';

interface Props {
  snapshot: ServiceSnapshot;
  lang: Lang;
  domain: Domain;
  demo: boolean;
  onLang: (lang: Lang) => void;
  onToast: (msg: string) => void;
  onCopy: (value: string) => void;
  onSnapshot: (s: ServiceSnapshot) => void;
  onStart: () => void;
  onStop: () => void;
  onGo: (page: Page) => void;
}

const ARGS_HINT = 'serve --profile {profile} --host 127.0.0.1 --port {port}';
type SetTab = 'lang' | 'view' | 'general' | 'proxy';
interface EngineForm {
  models_dir: string;
  output_dir: string;
  gpu_mode: string;
  gpu_device: string;
  auto_yield: boolean;
}

const shortVersion = (v?: string | null): string => {
  if (!v) return '';
  const s = v.split(' (')[0].trim();
  return s.length > 36 ? `${s.slice(0, 35)}…` : s;
};

export default function Settings({ snapshot, lang, domain, demo, onLang, onToast, onCopy, onSnapshot, onStart, onStop, onGo }: Props) {
  const t = (key: I18nKey, vars?: Record<string, string | number>) => translate(lang, key, vars);
  const [tab, setTab] = useState<SetTab>(domain === 'view' ? 'view' : 'lang');
  const [genTab, setGenTab] = useState<'basic' | 'storage' | 'advanced'>('basic');
  const [media, setMedia] = useState<MediaSnapshot | null>(null);
  const [engineForm, setEngineForm] = useState<EngineForm | null>(null);
  const [cfg, setCfg] = useState<AppConfig | null>(null);
  const [argsText, setArgsText] = useState('');
  const [saving, setSaving] = useState(false);
  const [strata, setStrata] = useState<StrataProbe | null>(null);
  const [engines, setEngines] = useState<EngineProbe[]>([]);
  const [ts, setTs] = useState<TailscaleStatus | null>(null);
  const [revealed, setRevealed] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [updates, setUpdates] = useState<UpdatesInfo | null>(null);
  const [accel, setAccel] = useState<AccelInfo | null>(null);
  const [appUpdate, setAppUpdate] = useState<AppUpdateInfo | null>(null);
  const [proxyTest, setProxyTest] = useState<ProxyTestResult | null>(null);
  const [proxyTesting, setProxyTesting] = useState(false);
  const [checkingUpdate, setCheckingUpdate] = useState(false);
  const [installingUpdate, setInstallingUpdate] = useState(false);
  const [updateStatus, setUpdateStatus] = useState('');
  const [clearConfirm, setClearConfirm] = useState(false);
  const [storage, setStorage] = useState<StorageInfo | null>(null);
  const [cleanConfirm, setCleanConfirm] = useState(false);
  const [rtInfo, setRtInfo] = useState<RuntimeInfo | null>(null);
  const [rtConfirm, setRtConfirm] = useState(false);
  const [rtBusy, setRtBusy] = useState(false);
  const enginesFieldRef = useRef<HTMLDivElement | null>(null);
  const enginesInputRef = useRef<HTMLInputElement | null>(null);
  const pendingEnginesFocus = useRef(false);
  const [enginesFlash, setEnginesFlash] = useState(false);
  const { askBeforeInstall, dialog: engineInstallDialog } = useEngineInstallPrompt(
    lang,
    onToast,
    (dir) => setCfg((prev) => (prev ? { ...prev, engines_dir: dir } : prev)),
  );
  const tsProgress = useInstallProgressMap();
  const strataProgress = tsProgress;
  const installingTs = isInstallActive(tsProgress.tailscale);
  const installingStrata = isInstallActive(tsProgress.strata);
  const installingLlama = isInstallActive(tsProgress.llamacpp);
  const llamaPhase = tsProgress.llamacpp?.phase ?? null;
  const llamaUpdatedAt = tsProgress.llamacpp?.updated_at ?? 0;
  const tsPhase = tsProgress.tailscale?.phase ?? null;
  const tsUpdatedAt = tsProgress.tailscale?.updated_at ?? 0;
  const strataPhase = tsProgress.strata?.phase ?? null;
  const strataUpdatedAt = tsProgress.strata?.updated_at ?? 0;

  useEffect(() => {
    if (demo) return;
    fetchConfig().then((c) => {
      if (c) {
        setCfg(c);
        setArgsText(c.strata_args.join(' '));
      }
    });
    fetchAccel().then(setAccel);
    fetchStrata().then(setStrata);
    fetchEngines().then((list) => list && setEngines(list));
    fetchTailscale().then(setTs);
    fetchUpdates().then(setUpdates);
    checkAppUpdate().then(setAppUpdate);
  }, [demo]);

  useEffect(() => {
    let hint: string | null = null;
    try {
      hint = localStorage.getItem('finestar.settingsTab');
      if (hint) localStorage.removeItem('finestar.settingsTab');
    } catch {}
    if (hint === 'lang' || hint === 'view' || hint === 'general' || hint === 'proxy') {
      setTab(hint);
      return;
    }
    setTab(domain === 'view' ? 'view' : 'lang');
  }, [domain]);

  useEffect(() => {
    if (demo || tab !== 'view') return;
    let alive = true;
    const poll = async () => {
      const m = await fetchMediaSnapshot();
      if (alive) setMedia(m);
    };
    poll();
    const timer = window.setInterval(poll, 3000);
    return () => {
      alive = false;
      window.clearInterval(timer);
    };
  }, [demo, tab]);

  useEffect(() => {
    if (!demo || tab !== 'view') return;
    setEngineForm({
      models_dir: demo ? '/Users/studio/models' : '',
      output_dir: demo ? '/Users/studio/outputs' : '',
      gpu_mode: 'exclusive',
      gpu_device: '0',
      auto_yield: true,
    });
  }, [demo, tab]);

  useEffect(() => {
    if (demo || tab !== 'view') return;
    fetchConfig().then((c) => {
      if (!c) return;
      setEngineForm({
        models_dir: c.media_models_dir ?? '',
        output_dir: c.media_output_dir ?? '',
        gpu_mode: c.media_gpu_mode ?? 'exclusive',
        gpu_device: c.media_gpu_device == null ? '' : String(c.media_gpu_device),
        auto_yield: !!c.media_auto_yield,
      });
    });
  }, [demo, tab]);

  const refreshMedia = async () => {
    const m = await fetchMediaSnapshot();
    setMedia(m);
  };

  const onDoctor = async () => {
    const doc = await runDoctor();
    await probeEngine();
    await refreshMedia();
    if (doc) onToast(doc.ok ? t('vset.detectPassed') : `${t('vset.detectFailed')}${doc.detail ? `：${doc.detail}` : ''}`);
  };

  const saveEngineForm = async () => {
    if (!engineForm) return;
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const current = await fetchConfig();
    if (!current) {
      onToast(t('vset.readConfigFail'));
      return;
    }
    const gpu = engineForm.gpu_device.trim();
    const res = await saveConfig({
      ...current,
      media_models_dir: engineForm.models_dir.trim(),
      media_output_dir: engineForm.output_dir.trim(),
      media_gpu_mode: engineForm.gpu_mode,
      media_gpu_device: gpu === '' ? null : Number(gpu),
      media_auto_yield: engineForm.auto_yield,
    });
    if (!res.ok) {
      onToast(res.error ?? t('toast.saveFailed', { error: 'unknown' }));
      return;
    }
    if (res.data) onSnapshot(res.data);
    onToast(t('set.saved'));
    await probeEngine();
    await refreshMedia();
  };

  const startEngineInstall = async () => {
    await askBeforeInstall('tela', true, async () => {
      const res = await installMediaEngine();
      if (!res.ok) {
        onToast(res.error ?? t('vset.engineNotReady'));
        return;
      }
      onToast(t('vset.engineDlStarted'));
      refreshMedia();
    });
  };

  const startFfmpegInstall = async () => {
    await askBeforeInstall('FFmpeg', true, async () => {
      const res = await installMediaFfmpeg();
      if (!res.ok) {
        onToast(res.error ?? t('vset.engineNotReady'));
        return;
      }
      onToast(t('vset.ffmpegDlStarted'));
      refreshMedia();
    });
  };

  const checkUpdate = async () => {
    if (demo) return;
    setCheckingUpdate(true);
    setUpdateStatus('');
    const info = await checkAppUpdate();
    setAppUpdate(info);
    setCheckingUpdate(false);
  };

  const installUpdate = async () => {
    if (demo || installingUpdate) return;
    setInstallingUpdate(true);
    setUpdateStatus(t('upd.staging'));
    const res = await applyAppUpdate();
    if (!res.ok) {
      setInstallingUpdate(false);
      setUpdateStatus(`${t('upd.failed')}${res.error ? `: ${res.error}` : ''}`);
      onToast(`${t('upd.failed')}${res.error ? `: ${res.error}` : ''}`);
      return;
    }
    setInstallingUpdate(false);
    setUpdateStatus(t('upd.started'));
  };

  useEffect(() => {
    if (demo) return;
    if (llamaPhase === 'done' || llamaPhase === 'failed') {
      fetchEngines().then((list) => list && setEngines(list));
      fetchConfig().then((c) => c && setCfg(c));
    }
  }, [demo, llamaPhase, llamaUpdatedAt, strataPhase, strataUpdatedAt]);

  const update = <K extends keyof AppConfig>(key: K, value: AppConfig[K]) => {
    setCfg((prev) => (prev ? { ...prev, [key]: value } : prev));
  };

  const save = async () => {
    if (!cfg) return;
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setSaving(true);
    const next: AppConfig = {
      ...cfg,
      strata_args: argsText.split(/\s+/).filter(Boolean),
      local_port: Number(cfg.local_port) || 18400,
      remote_ingress_port: Number(cfg.remote_ingress_port) || 18401,
      serve_port: Number(cfg.serve_port) || 8443,
      startup_timeout_secs: Number(cfg.startup_timeout_secs) || 300,
      log_retention_days: Math.min(90, Math.max(1, Number(cfg.log_retention_days) || 14)),
      close_behavior: cfg.close_behavior === 'tray' ? 'tray' : 'quit',
      download_concurrency: Math.min(8, Math.max(1, Number(cfg.download_concurrency) || 1)),
      download_segments: Math.min(16, Math.max(1, Number(cfg.download_segments) || 8)),
      download_proxy: cfg.download_proxy.trim() || 'system',
    };
    const res = await saveConfig(next);
    setSaving(false);
    if (res.ok) {
      if (next.language !== lang) onLang(next.language === 'en' ? 'en' : 'zh');
      if (res.data) onSnapshot(res.data);
      onToast(t('set.saved'));
      fetchStrata().then(setStrata);
      fetchEngines().then((list) => list && setEngines(list));
      fetchStorage().then(setStorage);
      fetchRuntimeInfo().then(setRtInfo);
    } else {
      onToast(t('toast.saveFailed', { error: res.error ?? 'unknown' }));
    }
  };

  const clearLogsNow = async () => {
    setClearConfirm(false);
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const res = await clearLogs();
    if (res.data) onSnapshot(res.data);
    if (res.ok) onToast(t('gen.cleared'));
    else if (res.error) onToast(res.error);
  };

  const fmtBytes = (bytes: number | null | undefined): string => {
    if (!bytes || bytes <= 0) return '0 MB';
    const gb = bytes / 1_073_741_824;
    if (gb >= 1) return `${gb.toFixed(2)} GB`;
    const mb = bytes / 1_048_576;
    return `${mb.toFixed(mb >= 100 ? 0 : 1)} MB`;
  };

  const fmtTime = (ts: number | null | undefined): string => {
    if (!ts) return '—';
    return new Date(ts * 1000).toLocaleString(lang === 'zh' ? 'zh-CN' : 'en-US', {
      month: '2-digit',
      day: '2-digit',
      hour: '2-digit',
      minute: '2-digit',
    });
  };

  const doCleanStorage = async () => {
    setCleanConfirm(false);
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const res = await cleanStorage();
    if (res.ok && res.result) {
      onToast(t('st.cleaned', { n: res.result.removed_files, size: fmtBytes(res.result.freed_bytes) }));
    } else if (res.error) {
      onToast(res.error);
    }
    fetchStorage().then(setStorage);
  };

  const flashEnginesField = () => {
    enginesFieldRef.current?.scrollIntoView({ behavior: 'smooth', block: 'center' });
    enginesInputRef.current?.focus({ preventScroll: true });
    setEnginesFlash(true);
    window.setTimeout(() => setEnginesFlash(false), 1600);
  };

  const openEnginesDirSetting = () => {
    if (tab === 'general' && genTab === 'storage') {
      flashEnginesField();
    } else {
      pendingEnginesFocus.current = true;
      setTab('general');
      setGenTab('storage');
    }
  };

  useEffect(() => {
    if (tab !== 'general' || genTab !== 'storage' || !pendingEnginesFocus.current || !cfg) return;
    pendingEnginesFocus.current = false;
    const timer = window.setTimeout(flashEnginesField, 60);
    return () => window.clearTimeout(timer);
  }, [tab, cfg]);

  const doOpenStorage = async (target: 'models' | 'logs' | 'engines') => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const res = await openStoragePath(target);
    if (!res.ok && res.error) onToast(res.error);
  };

  const doRollback = async () => {
    setRtConfirm(false);
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setRtBusy(true);
    const res = await rollbackRuntime();
    setRtBusy(false);
    if (res.runtime) setRtInfo(res.runtime);
    if (res.data) onSnapshot(res.data);
    if (res.ok) {
      onToast(t('rt.rolledBackToast'));
      fetchStrata().then(setStrata);
      fetchUpdates().then(setUpdates);
    } else if (res.error) {
      onToast(res.error);
    }
  };

  const toggleKey = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setBusy(true);
    try {
      if (snapshot.api_key_required) {
        const res = await postAction('/api/apikey', { action: 'disable' });
        setRevealed(null);
        if (res.data) onSnapshot(res.data);
        if (!res.ok && res.error) onToast(res.error);
      } else {
        const rotated = await rotateApiKey();
        if (!rotated.ok || !rotated.key) {
          onToast(rotated.error || t('toast.saveFailed', { error: 'API key' }));
          return;
        }
        const res = await postAction('/api/apikey', { action: 'enable' });
        if (res.data) onSnapshot(res.data);
        if (!res.ok) {
          onToast(res.error || t('toast.saveFailed', { error: 'API key' }));
          return;
        }
        setRevealed(rotated.key);
        onCopy(rotated.key);
        onToast(t('conn.keyEnabled'));
      }
    } finally {
      setBusy(false);
    }
  };

  const rotate = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const res = await rotateApiKey();
    if (res.ok && res.key) {
      setRevealed(res.key);
      onToast(t('conn.keyRotated'));
      const snap = await postAction('/api/apikey', { action: 'status' });
      if (snap.data) onSnapshot(snap.data);
    } else if (res.error) {
      onToast(res.error);
    }
  };

  const reveal = async () => {
    if (revealed) {
      setRevealed(null);
      return;
    }
    if (demo) {
      setRevealed('fsk_demo_key_not_real');
      return;
    }
    const key = await showApiKey();
    if (key) setRevealed(key);
  };

  const toggleBootApp = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    setBusy(true);
    const res = await setAutostart(!snapshot.autostart_app);
    setBusy(false);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(res.error);
  };

  const togglePreTune = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const current = await fetchConfig();
    if (!current) return;
    setBusy(true);
    const next = { ...current, tune_before_start: !(current.tune_before_start ?? false) };
    const res = await saveConfig(next);
    setBusy(false);
    if (res.ok) setCfg(next);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(t('toast.saveFailed', { error: res.error }));
  };

  const toggleBootService = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    const current = await fetchConfig();
    if (!current) return;
    setBusy(true);
    const res = await saveConfig({ ...current, autostart_service: !snapshot.autostart_service });
    setBusy(false);
    if (res.data) onSnapshot(res.data);
    if (!res.ok && res.error) onToast(t('toast.saveFailed', { error: res.error }));
  };

  useEffect(() => {
    if (demo) return;
    if (tsPhase === 'done' || tsPhase === 'failed') {
      const refresh = () => {
        fetchTailscale().then(setTs);
        fetchUpdates().then(setUpdates);
      };
      refresh();
      const t1 = window.setTimeout(refresh, 1500);
      const t2 = window.setTimeout(refresh, 4000);
      return () => {
        window.clearTimeout(t1);
        window.clearTimeout(t2);
      };
    }
  }, [demo, tsPhase, tsUpdatedAt]);

  useEffect(() => {
    if (demo) {
      setRtInfo({
        available: true,
        version: '0.2.32',
        detail: null,
        previous_version: '0.2.31',
        previous_saved_at: Math.floor(Date.now() / 1000) - 86400 * 2,
        can_rollback: true,
      });
      return;
    }
    fetchRuntimeInfo().then(setRtInfo);
  }, [demo]);

  useEffect(() => {
    if (tab !== 'general') return;
    if (demo) {
      setStorage({
        models_dir: '/Users/studio/models',
        data_dir: '/Users/studio/Library/Application Support/FineStar',
        logs_dir: '/Users/studio/Library/Application Support/FineStar/logs',
        models_bytes: 7_700_000_000,
        logs_bytes: 1_200_000,
        data_bytes: 62_000_000,
        disk_free_bytes: 180_000_000_000,
        disk_total_bytes: 500_000_000_000,
        models: [
          {
            id: 'demo-1',
            name: 'qwen3.8-flash-next',
            format: 'strata',
            quant: 'Q4_K_M',
            size_bytes: 2_800_000_000,
            path: '/Users/studio/models/qwen3.8-flash-next',
            last_used: Math.floor(Date.now() / 1000) - 3600,
            current: true,
            ready: true,
          },
          {
            id: 'demo-2',
            name: 'llama-3.3-8b-instruct',
            format: 'gguf',
            quant: 'Q4_K_M',
            size_bytes: 4_900_000_000,
            path: '/Users/studio/models/llama-3.3-8b-instruct-Q4_K_M.gguf',
            last_used: Math.floor(Date.now() / 1000) - 86400 * 3,
            current: false,
            ready: true,
          },
        ],
        cleanable_files: 1,
        cleanable_bytes: 524_288_000,
      });
      return;
    }
    fetchStorage().then(setStorage);
  }, [tab, demo]);

  useEffect(() => {
    if (demo) return;
    if (strataPhase === 'done' || strataPhase === 'failed') {
      fetchStrata().then(setStrata);
      fetchUpdates().then(setUpdates);
      fetchRuntimeInfo().then(setRtInfo);
    }
  }, [demo, strataPhase, strataUpdatedAt]);

  const installTs = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (installingTs) return;
    const res = await installTailscale();
    await refreshInstallProgress();
    if (res.ok) {
      if (res.started) onToast(t('prog.startedHint'));
    } else {
      onToast(`${t('rem.installFail')}${res.error ? `：${res.error}` : ''}`);
    }
  };

  const installStrata = async (firstTime: boolean) => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (installingStrata) return;
    await askBeforeInstall('Strata', firstTime, async () => {
      const res = await installStrataApi();
      await refreshInstallProgress();
      if (res.ok) {
        if (res.started) onToast(t('prog.startedHint'));
      } else {
        onToast(`${t('mod.installFail')}${res.error ? `：${res.error}` : ''}`);
      }
    });
  };

  const installLlama = async (firstTime: boolean) => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (installingLlama) return;
    await askBeforeInstall('llama.cpp', firstTime, async () => {
      const res = await installEngine('llama.cpp');
      await refreshInstallProgress();
      if (res.ok) {
        if (res.started) onToast(t('prog.startedHint'));
      } else {
        onToast(`${t('mod.llamaInstallFail')}${res.error ? `：${res.error}` : ''}`);
      }
    });
  };

  const pickModelsDir = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (!cfg) return;
    const res = await pickFolder(cfg.models_dir || undefined);
    if (res.ok && res.path) update('models_dir', res.path);
    else if (!res.ok && res.error) onToast(res.error);
  };

  const pickEnginesDir = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (!cfg) return;
    const res = await pickFolder(cfg.engines_dir || undefined);
    if (res.ok && res.path) update('engines_dir', res.path);
    else if (!res.ok && res.error) onToast(res.error);
  };

  const pickLlamaBin = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (!cfg) return;
    const res = await pickFile(cfg.llama_bin || undefined);
    if (res.ok && res.path) update('llama_bin', res.path);
    else if (!res.ok && res.error) onToast(res.error);
  };

  const pickStrataBin = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (!cfg) return;
    const res = await pickFile(cfg.strata_bin || undefined);
    if (res.ok && res.path) update('strata_bin', res.path);
    else if (!res.ok && res.error) onToast(res.error);
  };

  const pickTelaBin = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (!cfg) return;
    const res = await pickFile(cfg.media_tela_bin || undefined);
    if (res.ok && res.path) update('media_tela_bin', res.path);
    else if (!res.ok && res.error) onToast(res.error);
  };

  const pickFfmpegDir = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (!cfg) return;
    const res = await pickFolder(cfg.media_ffmpeg_dir || undefined);
    if (res.ok && res.path) update('media_ffmpeg_dir', res.path);
    else if (!res.ok && res.error) onToast(res.error);
  };

  const pickTsInstaller = async () => {
    if (demo) {
      onToast(t('set.demoNote'));
      return;
    }
    if (!cfg) return;
    const res = await pickFile(cfg.tailscale_installer || undefined);
    if (res.ok && res.path) update('tailscale_installer', res.path);
    else if (!res.ok && res.error) onToast(res.error);
  };

  const copyDiag = () => {
    const text = [
      `FineStar ${snapshot.version} ${snapshot.host_name} ${snapshot.platform}`,
      `state=${snapshot.state} model=${snapshot.model_name} local=${snapshot.local_base_url}`,
      `strata=${strata ? `${strata.available ? 'ok' : 'missing'} ${strata.version ?? strata.detail ?? ''}` : 'unknown'}`,
      `tailscale=${ts ? `${ts.installed ? 'installed' : 'missing'} running=${ts.running} dns=${ts.dns_name ?? '-'}` : 'unknown'}`,
      `api_key=${snapshot.api_key_required ? 'required' : 'off'}`,
      `config=${cfg ? JSON.stringify({ ...cfg, internal_api_key: cfg.internal_api_key ? '***' : null }) : 'unknown'}`,
    ].join('\n');
    onCopy(text);
  };

  const running = snapshot.state === 'available';
  const starting = ['preparing', 'starting', 'loading_model'].includes(snapshot.state);
  const stopping = snapshot.state === 'stopping';
  const startPhase = snapshot.start_message || (snapshot.state === 'preparing'
    ? t('svc.phasePreparing')
    : snapshot.state === 'loading_model'
      ? t('svc.phaseLoading')
      : t('svc.startingTitle'));
  const strataReady = !!strata?.available;
  const llama = engines.find((e) => e.engine === 'llama.cpp');
  const strataEngine = engines.find((e) => e.engine === 'strata');
  const maya = engines.find((e) => e.engine === 'maya');
  const anyEngineReady = strataReady || !!llama?.available || !!maya?.available;
  const modelReady = !!(cfg?.model_path?.trim() || snapshot.model_path);
  const serviceReady = anyEngineReady && modelReady;
  const svcBusy = starting || stopping;
  const startSecs = snapshot.start_elapsed_secs ?? 0;
  const engineSetup = media?.engine_setup;
  const ffmpegSetup = media?.ffmpeg_setup;
  const engineBusy = engineSetup?.state === 'downloading' || engineSetup?.state === 'extracting';
  const ffmpegBusy = ffmpegSetup?.state === 'downloading' || ffmpegSetup?.state === 'extracting';
  const fmtPct = (done: number, total: number) => (total > 0 ? Math.min(100, Math.round((done / total) * 100)) : 0);
  const enginePct = fmtPct(engineSetup?.downloaded_bytes ?? 0, engineSetup?.total_bytes ?? 0);
  const ffmpegPct = fmtPct(ffmpegSetup?.downloaded_bytes ?? 0, ffmpegSetup?.total_bytes ?? 0);
  const viewEngineReady = demo ? true : !!media?.engine.available;
  const viewFfmpegReady = demo ? true : !!media?.readiness.ffmpeg_ready;
  const proxyMode = cfg && cfg.download_proxy !== 'system' && cfg.download_proxy !== 'direct' ? 'custom' : cfg?.download_proxy ?? 'system';

  const runProxyTest = async () => {
    if (!cfg || proxyTesting) return;
    const value = proxyMode === 'custom' ? cfg.download_proxy.trim() : proxyMode;
    setProxyTesting(true);
    setProxyTest(null);
    const res = await testProxy(value);
    setProxyTesting(false);
    if (res.ok && res.data) setProxyTest(res.data);
    else onToast(res.error ?? t('proxy.testFailed'));
  };

  return (
    <section className="screen" id="screen-settings">
      <div className="pagehead">
        <h1>{t('set.title')}</h1>
        <span className="tag">SETTINGS · 01</span>
        <span className="sub">{t('set2.sub')}</span>
        <div className="right">
          <CopyButton lang={lang} labelKey="set.copyDiag" onClick={copyDiag} />
        </div>
      </div>
      <div className="pagescroll">
      {demo && <div className="banner warn">{t('set.demoNote')}</div>}
      <div className="grid setup-grid">
        <div className="panel" style={{ gridColumn: 'span 12' }}>
          <div className="tabs" role="tablist">
            {(['lang', 'view', 'general', 'proxy'] as const).map((id) => (
              <button key={id} type="button" role="tab" aria-selected={tab === id} className={tab === id ? 'on' : ''} onClick={() => setTab(id)}>
                {t(`set2.tab${id === 'lang' ? 'Lang' : id === 'view' ? 'View' : id === 'general' ? 'General' : 'Proxy'}`)}
              </button>
            ))}
          </div>
        </div>

        {tab === 'lang' && (
        <>
        {/* Step 1 · dependencies */}
        <div className="panel setup-step" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <span className="stepnum">1</span>
            <h2>{t('set.stepDeps')}</h2>
            <span className="en">DEPENDENCIES</span>
            <div className="r">
              <button className="btn ghost xs" type="button" onClick={openEnginesDirSetting}>
                {t('st.setEnginesDir')}
              </button>
              <span className={`pill ${anyEngineReady ? 'on' : 'warn'}`}>{anyEngineReady ? t('set.stepDone') : t('set.stepPending')}</span>
            </div>
          </div>
          <div className="eng-list">
            <div className="eng-row">
              <span className="eng-name">Strata</span>
              <span className={`eng-state ${strata?.available ? 'ok' : strata ? 'err' : ''}`} title={strata?.detail ?? undefined}>
                {strata
                  ? strata.available
                    ? `${t('set.strataOk')}${strata.version ? ` · ${shortVersion(strata.version)}` : ''}`
                    : t('set.strataMissing')
                  : '—'}
              </span>
              <span className="eng-path" title={strataEngine?.bin || undefined}>{strataEngine?.bin || '—'}</span>
              <span className="eng-actions">
                {strata && !strata.available && (
                  <button className="btn amber sm" disabled={installingStrata} onClick={() => void installStrata(true)}>
                    {installingStrata ? t('mod.installingStrata') : t('mod.installStrata')}
                  </button>
                )}
                {strata?.available && (updates?.strata.update_available || installingStrata) && (
                  <button className="btn amber sm" disabled={installingStrata} onClick={() => void installStrata(false)}>
                    {installingStrata ? t('upd.updating') : t('upd.update')}
                  </button>
                )}
                {rtInfo?.can_rollback && (
                  <button
                    className="btn ghost sm"
                    disabled={rtBusy || installingStrata}
                    onClick={() => setRtConfirm(true)}
                    title={rtInfo.previous_version ? `${rtInfo.previous_version}${rtInfo.previous_saved_at ? ` · ${t('rt.savedAt', { time: fmtTime(rtInfo.previous_saved_at) })}` : ''}` : undefined}
                  >
                    {rtBusy ? t('rt.rollingBack') : t('rt.rollback')}
                  </button>
                )}
                {installingStrata && <InstallProgressBar component="strata" progress={strataProgress} lang={lang} />}
              </span>
            </div>
            <div className="eng-row">
              <span className="eng-name">llama.cpp</span>
              <span className={`eng-state ${llama?.available ? 'ok' : llama ? 'err' : ''}`} title={llama?.detail ?? undefined}>
                {llama ? (llama.available ? `${t('set.engineOk')}${llama.version ? ` · ${shortVersion(llama.version)}` : ''}` : t('set.engineMissing')) : '—'}
              </span>
              <span className="eng-path" title={llama?.bin || undefined}>{llama?.bin || '—'}</span>
              <span className="eng-actions">
                {!llama?.available && (
                  <button className="btn amber sm" disabled={installingLlama} onClick={() => void installLlama(true)}>
                    {installingLlama ? t('mod.installingLlama') : t('mod.installLlama')}
                  </button>
                )}
                {llama?.available && (
                  <button className="btn amber sm" disabled={installingLlama} onClick={() => void installLlama(false)}>
                    {installingLlama ? t('upd.updating') : t('upd.update')}
                  </button>
                )}
                {installingLlama && <InstallProgressBar component="llamacpp" progress={tsProgress} lang={lang} />}
              </span>
            </div>
            <div className="eng-row">
              <span className="eng-name">Maya <span className="pill off">{t('set.optional')}</span></span>
              <span className={`eng-state ${maya?.available ? 'ok' : maya ? 'warn' : ''}`} title={maya && !maya.available ? t('set.mayaHint') : undefined}>
                {maya ? (maya.available ? `${t('set.engineOk')}${maya.version ? ` · ${shortVersion(maya.version)}` : ''}` : t('set.engineMissing')) : '—'}
              </span>
              <span className="eng-path" title={maya?.bin || undefined}>{maya?.bin || '—'}</span>
              <span className="eng-actions" />
            </div>
            <div className="eng-row">
              <span className="eng-name">Tailscale <span className="pill off">{t('set.optional')}</span></span>
              <span className={`eng-state ${ts?.installed ? (updates?.tailscale.update_available ? 'warn' : ts.running ? 'ok' : 'warn') : ts ? 'err' : ''}`} title={ts?.detail ?? undefined}>
                {ts ? `${ts.installed ? (ts.running ? 'Running' : 'Stopped') : t('rem.tsNotInstalled')}${ts.version ? ` · ${ts.version}` : ''}${ts.dns_name ? ` · ${ts.dns_name}` : ''}` : '—'}
              </span>
              <span className="eng-path" title={ts?.detail || undefined}>{ts?.detail || '—'}</span>
              <span className="eng-actions">
                {ts && !ts.installed && (
                  <button className="btn amber sm" disabled={installingTs} onClick={installTs}>
                    {installingTs ? t('rem.installing') : t('rem.installBtn')}
                  </button>
                )}
                {ts?.installed && (updates?.tailscale.update_available || installingTs) && (
                  <button className="btn amber sm" disabled={installingTs} onClick={installTs}>
                    {installingTs ? t('upd.updating') : t('upd.update')}
                  </button>
                )}
                {installingTs && <InstallProgressBar component="tailscale" progress={tsProgress} lang={lang} />}
              </span>
            </div>
          </div>
        </div>

        {/* Step 2 · model */}
        <div className="panel setup-step" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <span className="stepnum">2</span>
            <h2>{t('set.stepModel')}</h2>
            <span className="en">MODEL</span>
            <div className="r">
              <span className={`pill ${modelReady ? 'on' : 'warn'}`}>{modelReady ? t('set.modelReady') : t('set.modelNotReady')}</span>
            </div>
          </div>
          {cfg ? (
            <>
              <div className={`setup-status ${modelReady ? 'ok' : 'warn'}`}>
                <i />
                <span>
                  {modelReady
                    ? t('set.modelReadyHint', {
                        model: cfg.model_name || snapshot.model_name || cfg.model_path || snapshot.model_path || '—',
                      })
                    : t('set.modelNotReadyHint')}
                </span>
              </div>
              <div className="formactions">
                <button
                  className={`btn ${modelReady ? 'ghost' : 'amber cta-pulse'}`}
                  type="button"
                  onClick={() => onGo('models')}
                >
                  {t('set.goModels')}
                </button>
                <span className="small muted">{t('set.modelStepHint')}</span>
              </div>
              <details className="settings-fold">
                <summary>{t('set.manualModel')}</summary>
                <div className="formgrid settings-form model-step-form">
                  <div className="field">
                    <label>{t('set.modelName')}</label>
                    <input type="text" value={cfg.model_name} onChange={(e) => update('model_name', e.target.value)} placeholder="qwen3.8-flash-next" />
                  </div>
                  <div className="field">
                    <label>{t('set.modelPath')}</label>
                    <input type="text" value={cfg.model_path} onChange={(e) => update('model_path', e.target.value)} placeholder="/models/qwen3.8-flash-next.gguf" />
                    <span className="hint">{t('set.modelPathHint')}</span>
                  </div>
                </div>
                <div className="formactions">
                  <button className="btn" disabled={saving} onClick={save}>
                    {saving ? t('c.saving') : t('set.save')}
                  </button>
                </div>
              </details>
            </>
          ) : (
            <div className="pb small muted" style={{ padding: 12 }}>
              {t('set.demoNote')}
            </div>
          )}
        </div>

        {/* Step 3 · start service */}
        <div className="panel setup-step" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <span className="stepnum">3</span>
            <h2>{t('set.stepStart')}</h2>
            <span className="en">START</span>
            <div className="r">
              <span className={`pill ${running ? 'good' : starting ? 'warn' : serviceReady ? 'warn' : 'off'}`}>
                {running ? t('state.running') : stopping ? t('svc.stoppingTitle') : starting ? startPhase : serviceReady ? t('state.stopped') : t('set.stepPending')}
              </span>
            </div>
          </div>
          <div>
            <div className="kv">
              <span className="k">{t('set.currentModel')}</span>
              <span className="v">
                {snapshot.model_name || '—'}
                {snapshot.model_path ? ` · ${snapshot.model_path}` : ''}
              </span>
            </div>
            <div className="kv">
              <span className="k">{t('set.bootApp')}</span>
              <span className="v" style={{ fontFamily: 'inherit', color: 'var(--ink-2)' }}>{t('set.bootAppHint')}</span>
              <button className={`sw${snapshot.autostart_app ? ' on' : ''}`} disabled={busy} onClick={toggleBootApp} aria-label={t('set.bootApp')}>
                <i />
              </button>
            </div>
            <div className="kv">
              <span className="k">{t('set.bootService')}</span>
              <span className="v" style={{ fontFamily: 'inherit', color: 'var(--ink-2)' }}>{t('set.bootServiceHint')}</span>
              <button className={`sw${snapshot.autostart_service ? ' on' : ''}`} disabled={busy} onClick={toggleBootService} aria-label={t('set.bootService')}>
                <i />
              </button>
            </div>
            <div className="kv">
              <span className="k">{t('set.preTune')}</span>
              <span className="v" style={{ fontFamily: 'inherit', color: 'var(--ink-2)' }}>{t('set.preTuneHint')}</span>
              <button className={`sw${(cfg?.tune_before_start ?? false) ? ' on' : ''}`} disabled={busy} onClick={togglePreTune} aria-label={t('set.preTune')}>
                <i />
              </button>
            </div>
            <div className="kv">
              <span className="k">{t('set.keyTitle')}</span>
              <span className="v" style={{ fontFamily: 'inherit', color: 'var(--ink-2)' }}>{t('set.keyNote')}</span>
              <button
                type="button"
                className={`sw${snapshot.api_key_required ? ' on' : ''}`}
                disabled={busy}
                onClick={toggleKey}
                aria-label={t('set.keyTitle')}
                aria-pressed={snapshot.api_key_required}
              >
                <i />
              </button>
            </div>
            {snapshot.api_key_required && (
              <div className="kv" style={{ alignItems: 'flex-start' }}>
                <span className="k">{t('set.keyValue')}</span>
                <div style={{ flex: 1, minWidth: 0 }}>
                  <div className="codeblock" style={{ margin: 0, wordBreak: 'break-all' }}>
                    {revealed ?? snapshot.api_key_preview ?? t('set.keyEmpty')}
                  </div>
                  <div className="rowflex" style={{ marginTop: 8, flexWrap: 'wrap' }}>
                    <button className="btn ghost sm" disabled={busy} onClick={reveal}>
                      {revealed ? t('set.keyHide') : t('set.keyReveal')}
                    </button>
                    <button className="btn ghost sm" disabled={busy} onClick={rotate}>
                      {t('set.keyRotate')}
                    </button>
                    {revealed && (
                      <button className="btn ghost sm" onClick={() => onCopy(revealed)}>
                        {t('c.copy')}
                      </button>
                    )}
                  </div>
                </div>
              </div>
            )}
          </div>
          <div className="formactions">
            <button
              className={`btn ${running ? 'ghost' : 'amber'}`}
              disabled={svcBusy || (!running && !serviceReady)}
              onClick={running ? onStop : onStart}
            >
              {stopping ? t('svc.stoppingTitle') : starting ? t('power.starting') : running ? t('set.stopService') : t('set.startService')}
            </button>
            <button className="btn ghost" type="button" onClick={() => onGo('overview')}>
              {t('set.goOverview')}
            </button>
            <span className="small" style={{ color: starting ? 'var(--warn)' : !serviceReady && !running ? 'var(--warn)' : 'var(--ink-3)' }}>
              {starting
                ? snapshot.start_message || t('set.startingWait', { secs: startSecs })
                : !serviceReady && !running
                  ? t(anyEngineReady ? 'set.needModel' : 'set.needDeps')
                  : t('set.startNote')}
            </span>
          </div>
        </div>

        </>
        )}

        {tab === 'proxy' && (
          <div className="panel settings-narrow" style={{ gridColumn: 'span 12' }}>
            <div className="ph">
              <h2>{t('gen.proxyTitle')}</h2>
              <span className="en">DOWNLOAD PROXY</span>
            </div>
            {cfg ? (
              <>
                <div className="formgrid settings-form cols2">
                  <div className="field full">
                    <label>{t('gen.proxyTitle')}</label>
                    <Select
                      value={proxyMode}
                      options={[
                        { value: 'system', label: t('gen.proxySystem') },
                        { value: 'direct', label: t('gen.proxyDirect') },
                        { value: 'custom', label: t('gen.proxyCustom') },
                      ]}
                      onChange={(v) =>
                        update(
                          'download_proxy',
                          v === 'custom' ? (proxyMode === 'custom' ? cfg.download_proxy : 'http://127.0.0.1:7890') : v,
                        )
                      }
                      ariaLabel={t('gen.proxyTitle')}
                    />
                    {proxyMode === 'custom' && (
                      <input
                        type="text"
                        value={cfg.download_proxy}
                        placeholder={t('gen.proxyUrlPh')}
                        onChange={(e) => update('download_proxy', e.target.value)}
                        style={{ marginTop: 6 }}
                      />
                    )}
                    <span className="hint">{t('gen.proxyHint')}</span>
                    <span className="hint">{t('proxy.testDesc')}</span>
                    <div className="rowflex" style={{ marginTop: 6, flexWrap: 'wrap' }}>
                      <button
                        className="btn ghost sm"
                        type="button"
                        disabled={proxyTesting || (proxyMode === 'custom' && !cfg.download_proxy.trim())}
                        onClick={() => void runProxyTest()}
                      >
                        {proxyTesting ? t('proxy.testing') : t('proxy.testBtn')}
                      </button>
                      {proxyTest && (
                        <span className={`row-status ${proxyTest.ok ? 'ok' : 'warn'}`}>
                          <i />{proxyTest.ok ? t('proxy.testPassed') : t('proxy.testSomeFailed')}
                        </span>
                      )}
                    </div>
                    {proxyTest && (
                      <div className="proxy-test-list">
                        {proxyTest.targets.map((target) => (
                          <div key={target.id} className={`proxy-test-row ${target.ok ? 'ok' : 'err'}`}>
                            <span className="proxy-test-name">
                              {t(`proxy.target${target.id === 'github' ? 'Github' : target.id === 'hf' ? 'Hf' : 'Google'}`)}
                            </span>
                            <span className="proxy-test-res">
                              {target.ok
                                ? t('proxy.testOk', { ms: target.ms })
                                : t('proxy.testErr', { err: target.error ?? t('proxy.testBad') })}
                            </span>
                          </div>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
                <details className="settings-fold">
                  <summary>{t('gen.downloadAdv')}</summary>
                  <div className="formgrid settings-form cols2">
                    <div className="field">
                      <label>{t('gen.concurrency')}</label>
                      <input
                        type="number"
                        min={1}
                        max={8}
                        value={cfg.download_concurrency}
                        onChange={(e) => update('download_concurrency', Number(e.target.value))}
                      />
                      <span className="hint">{t('gen.concurrencyHint')}</span>
                    </div>
                    <div className="field">
                      <label>{t('gen.segments')}</label>
                      <input
                        type="number"
                        min={1}
                        max={16}
                        value={cfg.download_segments}
                        onChange={(e) => update('download_segments', Number(e.target.value))}
                      />
                      <span className="hint">{t('gen.segmentsHint')}</span>
                    </div>
                  </div>
                </details>
                <div className="formactions">
                  <button className="btn amber" disabled={saving} onClick={save}>
                    {saving ? t('c.saving') : t('set.save')}
                  </button>
                </div>
              </>
            ) : (
              <div className="pb small muted">{t('set.demoNote')}</div>
            )}
          </div>
        )}

        {tab === 'view' && (
        <>
          <div className="panel" style={{ gridColumn: 'span 7' }}>
            <div className="ph">
              <h2>{t('vset.title')}</h2>
              <span className="en">{t('vset.en')}</span>
              <div className="r">
                <button className="btn ghost xs" type="button" onClick={openEnginesDirSetting}>
                  {t('st.setEnginesDir')}
                </button>
                <span className={`pill ${demo || media?.readiness.ready ? 'view' : 'warn'}`}>
                  {demo || media?.readiness.ready ? t('vset.engineReady') : t('set.stepPending')}
                </span>
              </div>
            </div>
            <div className="mk-ready">
              <span>{t('vboard.tela')}</span>
              <span className="r">
                <span className="small muted">{demo ? 'v0.5.25 · tela' : media?.engine.version ? `tela ${media.engine.version}` : media?.engine.path ?? '—'}</span>
                <span className={`row-status ${viewEngineReady ? 'ok' : 'err'}`}><i />{viewEngineReady ? t('board.health.ok') : t('vset.engineNotReady')}</span>
                {!viewEngineReady && (
                  <button className="btn ghost xs" disabled={engineBusy} onClick={startEngineInstall}>
                    {engineBusy ? t('vset.engineDownloading') : t('vset.installEngine')}
                  </button>
                )}
              </span>
            </div>
            <div className="mk-ready">
              <span>{t('vboard.ffmpeg')}</span>
              <span className="r">
                <span className={`row-status ${viewFfmpegReady ? 'ok' : 'warn'}`}><i />{viewFfmpegReady ? t('board.health.ok') : t('set.stepPending')}</span>
                {!viewFfmpegReady && (
                  <button className="btn ghost xs" onClick={startFfmpegInstall}>
                    {t('vset.installFfmpeg')}
                  </button>
                )}
              </span>
            </div>
            {engineBusy && (
              <div className="pb" style={{ borderBottom: '1px solid var(--line-soft)', paddingTop: 6, paddingBottom: 6 }}>
                <div className="small" style={{ marginBottom: 4 }}>{engineSetup?.state === 'extracting' ? t('vset.engineDownloading') : `v${engineSetup?.version} · ${enginePct}%`}</div>
                <div className="vset-prog"><i style={{ width: `${engineSetup?.state === 'extracting' ? 100 : enginePct}%` }} /></div>
              </div>
            )}
            {engineSetup?.state === 'failed' && engineSetup.message && (
              <div className="pb" style={{ borderBottom: '1px solid var(--line-soft)', paddingTop: 6, paddingBottom: 6 }}>
                <div className="small" style={{ color: '#E08A78' }}>{engineSetup.message}</div>
              </div>
            )}
            {ffmpegBusy && (
              <div className="pb" style={{ borderBottom: '1px solid var(--line-soft)', paddingTop: 6, paddingBottom: 6 }}>
                <div className="small" style={{ marginBottom: 4 }}>{t('vset.ffmpegDownloading')} · {ffmpegPct}%</div>
                <div className="vset-prog"><i style={{ width: `${ffmpegSetup?.state === 'extracting' ? 100 : ffmpegPct}%` }} /></div>
              </div>
            )}
            {engineForm ? (
              <>
                <div className="formgrid mk-formgrid">
                  <div className="field">
                    <label>{t('vset.modelsDir')}</label>
                    <div className="inputgroup">
                      <input type="text" value={engineForm.models_dir} onChange={(e) => setEngineForm({ ...engineForm, models_dir: e.target.value })} />
                      <button className="btn" type="button" onClick={async () => {
                        const dir = await pickFolder();
                        if (dir.ok && dir.path) setEngineForm({ ...engineForm, models_dir: dir.path });
                      }}>{t('set.browse')}</button>
                    </div>
                  </div>
                  <div className="field">
                    <label>{t('vset.outputDir')}</label>
                    <div className="inputgroup">
                      <input type="text" value={engineForm.output_dir} onChange={(e) => setEngineForm({ ...engineForm, output_dir: e.target.value })} />
                      <button className="btn" type="button" onClick={async () => {
                        const dir = await pickFolder();
                        if (dir.ok && dir.path) setEngineForm({ ...engineForm, output_dir: dir.path });
                      }}>{t('set.browse')}</button>
                    </div>
                  </div>
                </div>
                <details className="settings-fold">
                  <summary>{t('set.gpuAdvanced')}</summary>
                  <div className="formgrid mk-formgrid">
                    <div className="field">
                      <label>{t('vset.gpuMode')}</label>
                      <Select
                        ariaLabel={t('vset.gpuMode')}
                        value={engineForm.gpu_mode}
                        options={[
                          { value: 'exclusive', label: t('vset.gpuModeExclusive') },
                          { value: 'partition', label: t('vset.gpuModePartition') },
                        ]}
                        onChange={(v) => setEngineForm({ ...engineForm, gpu_mode: v })}
                      />
                    </div>
                    <div className="field">
                      <label>{t('vset.gpuDevice')}</label>
                      <input type="text" value={engineForm.gpu_device} onChange={(e) => setEngineForm({ ...engineForm, gpu_device: e.target.value })} placeholder="0" />
                    </div>
                  </div>
                  <div className="mk-toggle-row">
                    <span>{t('vset.autoYield')}</span>
                    <button
                      className={`sw${engineForm.auto_yield ? ' on' : ''}`}
                      onClick={() => setEngineForm({ ...engineForm, auto_yield: !engineForm.auto_yield })}
                    ><i /></button>
                  </div>
                </details>
              </>
            ) : (
              <div className="pb small muted">{demo ? t('set.demoNote') : '—'}</div>
            )}
            <div className="svc-chain">
              <span className="chain-note" style={{ marginLeft: 0, whiteSpace: 'normal' }}>{t('vset.saveHint')}</span>
              <button className="btn ghost sm" onClick={() => probeEngine().then(refreshMedia)}>{t('vset.reprobe')}</button>
              <button className="btn ghost sm" onClick={onDoctor}>{t('vset.doctor')}</button>
              <button className="btn amber sm" style={{ marginLeft: 'auto' }} disabled={!engineForm} onClick={saveEngineForm}>{t('set.save')}</button>
            </div>
          </div>

          <details className="panel settings-fold-panel" style={{ gridColumn: 'span 5' }}>
            <summary>
              <h2>{t('vset.info')}</h2>
              <span className="en">INFO</span>
              <span className="small muted">{t('set.infoFold')}</span>
            </summary>
            <div className="settings-fold-body">
            <div className="kv"><span className="k">{t('vset.enginePath')}</span><span className="v">{demo ? 'tela' : media?.engine.path ?? media?.engine.detail ?? '—'}</span></div>
            <div className="kv"><span className="k">FFmpeg</span><span className="v">{demo ? 'ffmpeg' : media?.readiness.ffmpeg_detail || '—'}</span></div>
            <div className="kv"><span className="k">{t('vset.doctorState')}</span><span className={`v${demo || media?.doctor_ok ? ' live' : ''}`}>{demo ? t('vset.passed') : media?.doctor_ok == null ? t('vset.notRun') : media.doctor_ok ? t('vset.passed') : t('vset.failed')}</span></div>
            <div className="kv"><span className="k">{t('vset.gpuPolicy')}</span><span className="v">{t('vset.gpuPolicyText', { mode: media?.gpu.mode === 'partition' ? t('vset.gpuModePartition') : t('vset.gpuModeExclusive'), llm: media?.gpu.llm_device ?? 0, view: media?.gpu.media_device ?? 0 })}</span></div>
            <div className="kv"><span className="k">{t('set.modelsDir')}</span><span className="v">{demo ? '/Users/studio/models' : media?.models_dir ?? '—'}</span></div>
            <div className="kv"><span className="k">{t('vset.outputDir')}</span><span className="v">{demo ? '/Users/studio/outputs' : media?.output_dir ?? '—'}</span></div>
            <div className="note">{t('domain.mutex')}</div>
            </div>
          </details>
        </>
        )}

        {tab === 'general' && (
        <>
          <div className="panel settabs-panel" style={{ gridColumn: 'span 12' }}>
            <div className="subtabs" role="tablist">
              {(['basic', 'storage', 'advanced'] as const).map((id) => (
                <button key={id} type="button" role="tab" aria-selected={genTab === id} className={genTab === id ? 'on' : ''} onClick={() => setGenTab(id)}>
                  {t(`set2.tab${id === 'basic' ? 'Basic' : id === 'storage' ? 'Storage' : 'Advanced'}`)}
                </button>
              ))}
            </div>
          </div>

          {genTab === 'basic' && (
          <div className="panel" style={{ gridColumn: 'span 12' }}>
            <div className="ph">
              <h2>{t('gen.basicTitle')}</h2>
              <span className="en">{t('gen.basicEn')}</span>
            </div>
            {cfg ? (
              <>
                <div className="formgrid settings-form cols2">
                  <div className="field">
                    <label>{t('gen.closeTitle')}</label>
                    <Select
                      value={cfg.close_behavior === 'tray' ? 'tray' : 'quit'}
                      options={[
                        { value: 'tray', label: t('gen.closeTray') },
                        { value: 'quit', label: t('gen.closeQuit') },
                      ]}
                      onChange={(v) => update('close_behavior', v)}
                      ariaLabel={t('gen.closeTitle')}
                    />
                    <span className="hint">{t('gen.closeHint')}</span>
                  </div>
                  <div className="field">
                    <label>{t('gen.retentionTitle')}</label>
                    <input
                      type="number"
                      min={1}
                      max={90}
                      value={cfg.log_retention_days}
                      onChange={(e) => update('log_retention_days', Number(e.target.value))}
                    />
                    <span className="hint">{t('gen.retentionHint')}</span>
                  </div>
                </div>
                <div className="formactions">
                  <button className="btn ghost sm" type="button" onClick={() => setClearConfirm(true)}>
                    {t('gen.clearLogs')}
                  </button>
                  <span className="small muted" style={{ marginLeft: 'auto' }}>config.json</span>
                  <button className="btn amber" disabled={saving} onClick={save}>
                    {saving ? t('c.saving') : t('set.save')}
                  </button>
                </div>
              </>
            ) : (
              <div className="pb small muted">{t('set.demoNote')}</div>
            )}
          </div>
          )}

          {genTab === 'storage' && (
          <div className="panel" style={{ gridColumn: 'span 12' }}>
            <div className="ph">
              <h2>{t('st.title')}</h2>
              <span className="en">{t('st.en')}</span>
              <div className="r">
                <button className="btn ghost sm" onClick={() => doOpenStorage('models')}>
                  {t('st.openModels')}
                </button>
                <button className="btn ghost sm" onClick={() => doOpenStorage('engines')}>
                  {t('st.openEngines')}
                </button>
                <button className="btn ghost sm" onClick={() => doOpenStorage('logs')}>
                  {t('st.openLogs')}
                </button>
              </div>
            </div>
            {cfg ? (
              <>
                <div className="formgrid settings-form storage-dirs">
                  <div className="field">
                    <label>{t('st.modelsDir')}</label>
                    <div className="rowflex" style={{ alignItems: 'stretch', flexWrap: 'nowrap' }}>
                      <div className="inputgroup">
                        <input
                          type="text"
                          value={cfg.models_dir}
                          onChange={(e) => update('models_dir', e.target.value)}
                          placeholder={storage?.models_dir ?? t('set.modelsDirPlaceholder')}
                        />
                        <button className="btn" type="button" onClick={pickModelsDir}>
                          {t('set.browse')}
                        </button>
                      </div>
                      {cfg.models_dir && (
                        <button className="btn ghost sm" type="button" onClick={() => update('models_dir', '')} style={{ flex: 'none' }}>
                          {t('set.reset')}
                        </button>
                      )}
                    </div>
                    <span className="hint">{t('st.modelsDirHint')}</span>
                  </div>
                  <div
                    className="field"
                    ref={enginesFieldRef}
                    style={enginesFlash ? { outline: '2px solid #E9A23C', outlineOffset: 6, borderRadius: 8, transition: 'outline-color .25s' } : { outline: '2px solid transparent', outlineOffset: 6, borderRadius: 8, transition: 'outline-color .25s' }}
                  >
                    <label>{t('st.enginesDir')}</label>
                    <div className="rowflex" style={{ alignItems: 'stretch', flexWrap: 'nowrap' }}>
                      <div className="inputgroup">
                        <input
                          ref={enginesInputRef}
                          type="text"
                          value={cfg.engines_dir ?? ''}
                          onChange={(e) => update('engines_dir', e.target.value)}
                          placeholder={t('st.enginesDirPlaceholder')}
                        />
                        <button className="btn" type="button" onClick={pickEnginesDir}>
                          {t('set.browse')}
                        </button>
                      </div>
                      {cfg.engines_dir && (
                        <button className="btn ghost sm" type="button" onClick={() => update('engines_dir', '')} style={{ flex: 'none' }}>
                          {t('set.reset')}
                        </button>
                      )}
                    </div>
                    <span className="hint">{t('st.enginesDirHint')}</span>
                  </div>
                </div>
                <details className="settings-fold">
                  <summary>{t('st.manualBins')}</summary>
                <div className="storage-sub">
                  <div className="storage-subhead">
                    <span>{t('st.installedTitle')}</span>
                    <span className="small muted">{t('st.installedHint')}</span>
                  </div>
                  <div className="formgrid settings-form storage-dirs">
                    <div className="field">
                      <label>{t('set.llamaBin')}</label>
                      <div className="rowflex" style={{ alignItems: 'stretch', flexWrap: 'nowrap' }}>
                        <div className="inputgroup">
                          <input type="text" value={cfg.llama_bin} onChange={(e) => update('llama_bin', e.target.value)} placeholder="llama-server" />
                          <button className="btn" type="button" onClick={pickLlamaBin}>{t('set.browse')}</button>
                        </div>
                        {cfg.llama_bin.trim() !== 'llama-server' && (
                          <button className="btn ghost sm" type="button" onClick={() => update('llama_bin', 'llama-server')} style={{ flex: 'none' }}>
                            {t('set.reset')}
                          </button>
                        )}
                      </div>
                    </div>
                    <div className="field">
                      <label>{t('set.strataBin')}</label>
                      <div className="rowflex" style={{ alignItems: 'stretch', flexWrap: 'nowrap' }}>
                        <div className="inputgroup">
                          <input type="text" value={cfg.strata_bin} onChange={(e) => update('strata_bin', e.target.value)} placeholder="strata" />
                          <button className="btn" type="button" onClick={pickStrataBin}>{t('set.browse')}</button>
                        </div>
                        {cfg.strata_bin.trim() !== 'strata' && (
                          <button className="btn ghost sm" type="button" onClick={() => update('strata_bin', 'strata')} style={{ flex: 'none' }}>
                            {t('set.reset')}
                          </button>
                        )}
                      </div>
                    </div>
                    <div className="field">
                      <label>{t('vset.telaBin')}</label>
                      <div className="rowflex" style={{ alignItems: 'stretch', flexWrap: 'nowrap' }}>
                        <div className="inputgroup">
                          <input type="text" value={cfg.media_tela_bin} onChange={(e) => update('media_tela_bin', e.target.value)} placeholder="tela" />
                          <button className="btn" type="button" onClick={pickTelaBin}>{t('set.browse')}</button>
                        </div>
                        {cfg.media_tela_bin.trim() !== 'tela' && (
                          <button className="btn ghost sm" type="button" onClick={() => update('media_tela_bin', 'tela')} style={{ flex: 'none' }}>
                            {t('set.reset')}
                          </button>
                        )}
                      </div>
                    </div>
                    <div className="field">
                      <label>{t('vset.ffmpegDir')}</label>
                      <div className="rowflex" style={{ alignItems: 'stretch', flexWrap: 'nowrap' }}>
                        <div className="inputgroup">
                          <input type="text" value={cfg.media_ffmpeg_dir} onChange={(e) => update('media_ffmpeg_dir', e.target.value)} placeholder="auto" />
                          <button className="btn" type="button" onClick={pickFfmpegDir}>{t('set.browse')}</button>
                        </div>
                        {cfg.media_ffmpeg_dir && (
                          <button className="btn ghost sm" type="button" onClick={() => update('media_ffmpeg_dir', '')} style={{ flex: 'none' }}>
                            {t('set.reset')}
                          </button>
                        )}
                      </div>
                    </div>
                  </div>
                </div>
                </details>
                <div className="formactions">
                  <button className="btn amber" disabled={saving} onClick={save}>
                    {saving ? t('c.saving') : t('set.save')}
                  </button>
                </div>
              </>
            ) : (
              <div className="pb small muted">{t('set.demoNote')}</div>
            )}
            {storage && (
              <>
                <div className="storage-stats">
                  <span><em>{t('st.modelsBytes')}</em>{fmtBytes(storage.models_bytes)}</span>
                  <span><em>{t('st.logsBytes')}</em>{fmtBytes(storage.logs_bytes)}</span>
                  <span><em>{t('st.dataBytes')}</em>{fmtBytes(storage.data_bytes)}</span>
                  <span><em>{t('st.disk')}</em>{storage.disk_free_bytes != null && storage.disk_total_bytes != null ? t('st.diskValue', { free: fmtBytes(storage.disk_free_bytes), total: fmtBytes(storage.disk_total_bytes) }) : '—'}</span>
                </div>
                <div className="storage-paths">
                  <div className="storage-path"><span className="k">{t('st.dataDir')}</span><span className="v" title={storage.data_dir}>{storage.data_dir}</span></div>
                  <div className="storage-path"><span className="k">{t('st.logsDir')}</span><span className="v" title={storage.logs_dir}>{storage.logs_dir}</span></div>
                </div>
                <div className="mk-ready">
                  <span>{t('st.cleanTitle')}</span>
                  <span className="r">
                    <span className="small muted">{storage.cleanable_files > 0 ? t('st.cleanDesc') : t('st.cleanNone')}</span>
                    {storage.cleanable_files > 0 && (
                      <button className="btn ghost sm" onClick={() => setCleanConfirm(true)}>
                        {t('st.cleanBtn', { n: storage.cleanable_files, size: fmtBytes(storage.cleanable_bytes) })}
                      </button>
                    )}
                  </span>
                </div>
                <details className="settings-fold">
                  <summary>{t('st.modelListTitle', { n: storage.models.length })}</summary>
                <div className="tablewrap">
                  <table className="table">
                    <thead>
                      <tr>
                        <th>{t('st.colName')}</th>
                        <th style={{ width: 96 }}>{t('st.colSize')}</th>
                        <th style={{ width: 128 }}>{t('st.colLastUsed')}</th>
                        <th>{t('st.colPath')}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {storage.models.length === 0 ? (
                        <tr>
                          <td colSpan={4} className="small muted">{t('st.emptyModels')}</td>
                        </tr>
                      ) : (
                        storage.models.map((m) => (
                          <tr key={m.id}>
                            <td>
                              {m.name}
                              {m.quant ? ` · ${m.quant}` : ''}
                              {m.current && <span className="pill on" style={{ marginLeft: 6 }}>{t('st.current')}</span>}
                            </td>
                            <td>{fmtBytes(m.size_bytes)}</td>
                            <td>{fmtTime(m.last_used)}</td>
                            <td style={{ color: 'var(--ink-2)', wordBreak: 'break-all' }}>{m.path}</td>
                          </tr>
                        ))
                      )}
                    </tbody>
                  </table>
                </div>
                </details>
              </>
            )}
          </div>
          )}

        {genTab === 'advanced' && (
        <div className="panel settings-advanced-open" style={{ gridColumn: 'span 12' }}>
          <div className="ph">
            <h2>{t('set.advanced')}</h2>
            <span className="en">ADVANCED</span>
            <div className="r"><span className="small muted">{t('set.advancedHint')}</span></div>
          </div>
          <div className="advanced-intro">{t('set.advancedNote')}</div>
          <div className="advanced-body">
            {cfg ? (
              <div className="formgrid settings-form">
                <div className="field">
                  <label>{t('set.upstream')}</label>
                  <input type="text" value={cfg.upstream_url} onChange={(e) => update('upstream_url', e.target.value)} placeholder="http://127.0.0.1:8080" />
                </div>
                <div className="field">
                  <label>{t('set.tailscaleBin')}</label>
                  <input type="text" value={cfg.tailscale_bin} onChange={(e) => update('tailscale_bin', e.target.value)} placeholder="tailscale" />
                </div>
                <div className="field">
                  <label>{t('set.localPort')}</label>
                  <input type="number" value={cfg.local_port} onChange={(e) => update('local_port', Number(e.target.value))} />
                </div>
                <div className="field">
                  <label>{t('set.remotePort')}</label>
                  <input type="number" value={cfg.remote_ingress_port} onChange={(e) => update('remote_ingress_port', Number(e.target.value))} />
                </div>
                <div className="field">
                  <label>{t('set.servePort')}</label>
                  <input type="number" value={cfg.serve_port} onChange={(e) => update('serve_port', Number(e.target.value))} />
                </div>
                <div className="field">
                  <label>{t('set.startupTimeout')}</label>
                  <input type="number" value={cfg.startup_timeout_secs} onChange={(e) => update('startup_timeout_secs', Number(e.target.value))} />
                </div>
                <div className="field">
                  <label>{t('set.language')}</label>
                  <Select
                    value={lang}
                    options={[
                      { value: 'zh', label: t('set.langZh') },
                      { value: 'en', label: t('set.langEn') },
                    ]}
                    onChange={(v) => onLang(v === 'en' ? 'en' : 'zh')}
                    ariaLabel={t('set.language')}
                  />
                </div>
                <div className="field wide">
                  <label>{t('set.strataArgs')}</label>
                  <textarea value={argsText} onChange={(e) => setArgsText(e.target.value)} placeholder={ARGS_HINT} rows={2} />
                </div>
              </div>
            ) : (
              <div className="pb small muted" style={{ padding: 12 }}>
                {t('set.demoNote')}
              </div>
            )}

            <div className="advanced-section">
              <div className="ph">
                <h2>{t('set.accelTitle')}</h2>
                <span className="en">ACCEL</span>
              </div>
              {cfg ? (
                <>
                  <div className="formgrid accel-form">
                    <div className="field">
                      <label>{t('set.githubMirror')}</label>
                      <input
                        type="text"
                        value={cfg.github_mirror}
                        onChange={(e) => update('github_mirror', e.target.value)}
                        placeholder="ghspeed"
                      />
                      <span className="hint">{t('set.githubMirrorHint')}</span>
                      {accel && (
                        <div className="rowflex" style={{ marginTop: 5, flexWrap: 'wrap' }}>
                          <button
                            className={`btn sm ${cfg.github_mirror === 'ghspeed' ? 'amber' : 'ghost'}`}
                            onClick={() => update('github_mirror', 'ghspeed')}
                          >
                            {t('set.githubAuto')}
                          </button>
                          <button
                            className={`btn sm ${cfg.github_mirror === 'direct' ? 'amber' : 'ghost'}`}
                            onClick={() => update('github_mirror', 'direct')}
                          >
                            {t('set.githubDirect')}
                          </button>
                          {accel.github_mirror_presets.map((url) => (
                            <button
                              key={url}
                              className={`btn sm ${cfg.github_mirror === url ? 'amber' : 'ghost'}`}
                              onClick={() => update('github_mirror', url)}
                            >
                              {url}
                            </button>
                          ))}
                        </div>
                      )}
                      {accel && (
                        <div className="small" style={{ marginTop: 5, color: 'var(--ink-3)', lineHeight: 1.55 }}>
                          <div>
                            {accel.ghspeed.installed
                              ? `${t('set.ghspeedDetected')}${accel.ghspeed.mirrors.length > 0 ? ` · ${t('set.ghspeedMirrors')}: ${accel.ghspeed.mirrors.join(' , ')}` : ` · ${t('set.ghspeedNoMirrors')}`}`
                              : t('set.ghspeedMissing')}
                            {accel.ghspeed.hosts_pinned ? ` · ${t('set.ghspeedHosts')}` : ''}
                          </div>
                          <div style={{ fontFamily: 'var(--mono)', wordBreak: 'break-all' }}>
                            {cfg.github_mirror === 'ghspeed' || cfg.github_mirror === 'auto'
                              ? `${t('set.ghspeedActive')}: ${accel.active_github_mirrors.length > 0 ? accel.active_github_mirrors.join(' , ') : t('set.githubDirect')}`
                              : ''}
                          </div>
                        </div>
                      )}
                    </div>
                    <div className="field">
                      <label>{t('set.hfEndpoint')}</label>
                      <input
                        type="text"
                        value={cfg.hf_endpoint}
                        onChange={(e) => update('hf_endpoint', e.target.value)}
                        placeholder={accel?.default_hf_endpoint ?? 'https://hf-mirror.com'}
                      />
                      <span className="hint">{t('set.hfEndpointHint')}</span>
                      {accel && (
                        <div className="rowflex" style={{ marginTop: 5, flexWrap: 'wrap' }}>
                          {accel.hf_endpoint_presets.map((url) => (
                            <button
                              key={url}
                              className={`btn sm ${cfg.hf_endpoint === url ? 'amber' : 'ghost'}`}
                              onClick={() => update('hf_endpoint', url)}
                            >
                              {url}
                            </button>
                          ))}
                        </div>
                      )}
                    </div>
                    <div className="field">
                      <label>{t('set.tsMirror')}</label>
                      <input
                        type="text"
                        value={cfg.tailscale_mirror}
                        onChange={(e) => update('tailscale_mirror', e.target.value)}
                        placeholder="https://mirror.example.com/tailscale"
                      />
                      <span className="hint">{t('set.tsMirrorHint')}</span>
                    </div>
                    <div className="field">
                      <label>{t('set.tsInstaller')}</label>
                      <div className="rowflex" style={{ alignItems: 'stretch', flexWrap: 'nowrap' }}>
                        <div className="inputgroup">
                          <input
                            type="text"
                            value={cfg.tailscale_installer}
                            onChange={(e) => update('tailscale_installer', e.target.value)}
                            placeholder={t('set.tsInstallerPlaceholder')}
                          />
                          <button className="btn" type="button" onClick={pickTsInstaller}>
                            {t('set.browse')}
                          </button>
                        </div>
                        {cfg.tailscale_installer && (
                          <button className="btn ghost sm" type="button" onClick={() => update('tailscale_installer', '')} style={{ flex: 'none' }}>
                            {t('set.reset')}
                          </button>
                        )}
                      </div>
                      <span className="hint">{t('set.tsInstallerHint')}</span>
                    </div>
                  </div>
                  <div className="formactions">
                    <span className="small muted">{t('set.accelNote')}</span>
                    <button className="btn amber" disabled={saving} onClick={save}>{saving ? t('c.saving') : t('set.save')}</button>
                  </div>
                </>
              ) : (
                <div className="pb small muted" style={{ padding: 12 }}>
                  {t('set.demoNote')}
                </div>
              )}
            </div>

            <div className="advanced-section">
              <div className="ph">
                <h2>{t('set.diagTitle')}</h2>
                <span className="en">DIAG</span>
              </div>
              <div className="kv">
                <span className="k">Version</span>
                <span className="v">
                  FineStar {snapshot.version} · {snapshot.host_name} · {snapshot.platform}
                </span>
              </div>
              <div className="note" style={{ margin: '0 12px 8px', paddingTop: 6 }}>
                {t('set.bootNote')}
              </div>
            </div>

            <div className="advanced-section">
              <div className="ph">
                <h2>{t('upd.appTitle')}</h2>
                <span className="en">APP UPDATE</span>
                <div className="r">
                  {appUpdate?.available && <span className="pill warn">{appUpdate.latest_version}</span>}
                </div>
              </div>
              <div className="kv">
                <span className="k">{t('upd.current')}</span>
                <span className="v">FineStar {snapshot.version}</span>
              </div>
              <div className="kv">
                <span className="k">{t('upd.latestVer')}</span>
                <span className="v" style={{ color: appUpdate?.available ? '#E6BF6E' : appUpdate?.latest_version ? '#8FBF6A' : 'var(--ink-3)' }}>
                  {appUpdate?.latest_version ?? '—'}
                </span>
              </div>
              <div className="pb" style={{ padding: '6px 12px 10px' }}>
                <div className="rowflex" style={{ flexWrap: 'wrap' }}>
                  <button className="btn ghost sm" disabled={demo || checkingUpdate || installingUpdate} onClick={checkUpdate}>
                    {checkingUpdate ? t('upd.checking') : t('upd.check')}
                  </button>
                  {appUpdate?.available && (
                    <button className="btn amber sm" disabled={installingUpdate || checkingUpdate} onClick={installUpdate}>
                      {installingUpdate ? t('upd.staging') : t('upd.install')}
                    </button>
                  )}
                </div>
                {updateStatus ? (
                  <div className="small" style={{ marginTop: 6, color: updateStatus.startsWith(t('upd.failed')) ? '#E08A78' : 'var(--ink-2)' }}>{updateStatus}</div>
                ) : appUpdate?.error ? (
                  <div className="small" style={{ marginTop: 6, color: '#E08A78' }}>{appUpdate.error}</div>
                ) : appUpdate && !appUpdate.available ? (
                  <div className="small" style={{ marginTop: 6, color: '#8FBF6A' }}>{t('upd.upToDate')}</div>
                ) : null}
                {appUpdate?.available && <div className="small muted" style={{ marginTop: 6 }}>{t('upd.installNote')}</div>}
              </div>
            </div>

            <div className="formactions">
              <button className="btn amber" disabled={saving || !cfg} onClick={save}>
                {saving ? t('c.saving') : t('set.save')}
              </button>
              <span className="small muted">{cfg?.language === 'en' ? 'English' : '中文'} · config.json</span>
            </div>
          </div>
        </div>
        )}
        </>
        )}

      </div>
      </div>
      {clearConfirm && (
        <ConfirmDialog
          lang={lang}
          title={t('gen.clearLogsTitle')}
          body={t('gen.clearLogsBody')}
          onClose={() => setClearConfirm(false)}
          actions={[
            { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setClearConfirm(false) },
            { label: t('gen.clearLogsConfirm'), kind: 'err', onClick: clearLogsNow },
          ]}
        />
      )}
      {cleanConfirm && storage && (
        <ConfirmDialog
          lang={lang}
          title={t('st.cleanConfirmTitle')}
          body={t('st.cleanConfirmBody', { n: storage.cleanable_files, size: fmtBytes(storage.cleanable_bytes) })}
          onClose={() => setCleanConfirm(false)}
          actions={[
            { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setCleanConfirm(false) },
            { label: t('st.cleanBtn', { n: storage.cleanable_files, size: fmtBytes(storage.cleanable_bytes) }), kind: 'err', onClick: doCleanStorage },
          ]}
        />
      )}
      {rtConfirm && (
        <ConfirmDialog
          lang={lang}
          title={t('rt.rollbackTitle')}
          body={t('rt.rollbackBody')}
          onClose={() => setRtConfirm(false)}
          actions={[
            { label: t('dlg.cancel'), kind: 'ghost', onClick: () => setRtConfirm(false) },
            { label: t('rt.rollbackConfirm'), kind: 'amber', onClick: () => { void doRollback(); } },
          ]}
        />
      )}
      {engineInstallDialog}
    </section>
  );
}
