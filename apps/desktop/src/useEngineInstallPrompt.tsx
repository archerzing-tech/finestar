import { useCallback, useState, type ReactNode } from 'react';
import ConfirmDialog from './ConfirmDialog';
import { fetchConfig, pickFolder, saveConfig } from './api';
import { translate } from './i18n';
import type { Lang } from './types';

interface PendingInstall {
  engine: string;
  run: () => Promise<void> | void;
}

interface Result {
  askBeforeInstall: (engine: string, firstTime: boolean, run: () => Promise<void> | void) => Promise<void>;
  dialog: ReactNode;
}

/// On the first install of an engine, ask the user where engines should be
/// installed before starting the download. The chosen folder is saved as
/// `engines_dir` so subsequent engine installs and updates follow it.
export function useEngineInstallPrompt(
  lang: Lang,
  onToast: (msg: string) => void,
  onDirSaved?: (dir: string) => void,
): Result {
  const [pending, setPending] = useState<PendingInstall | null>(null);
  const [busy, setBusy] = useState(false);

  const t = useCallback(
    (key: Parameters<typeof translate>[1], vars?: Record<string, string | number>) =>
      translate(lang, key, vars),
    [lang],
  );

  const cancel = useCallback(() => {
    setPending(null);
    onToast(t('dlg.engineInstallDir.cancelled'));
  }, [onToast, t]);

  const askBeforeInstall = useCallback(
    async (engine: string, firstTime: boolean, run: () => Promise<void> | void) => {
      if (!firstTime) {
        await run();
        return;
      }
      const cfg = await fetchConfig();
      if (!cfg) {
        await run();
        return;
      }
      if (cfg.engines_dir.trim()) {
        await run();
        return;
      }
      setPending({ engine, run });
    },
    [],
  );

  const proceed = useCallback(
    async (chooseFolder: boolean) => {
      const task = pending;
      if (!task || busy) return;
      setBusy(true);
      try {
        if (chooseFolder) {
          const picked = await pickFolder(undefined, t('dlg.engineInstallDir.title'));
          if (!picked.ok) {
            onToast(t('dlg.engineInstallDir.pickFailed', { error: picked.error ?? 'unknown' }));
            return;
          }
          if (!picked.path) {
            cancel();
            return;
          }
          const cfg = await fetchConfig();
          if (!cfg) {
            onToast(t('dlg.engineInstallDir.saveFailed', { error: 'config unavailable' }));
            return;
          }
          const saved = await saveConfig({ ...cfg, engines_dir: picked.path });
          if (!saved.ok) {
            onToast(t('dlg.engineInstallDir.saveFailed', { error: saved.error ?? 'unknown' }));
            return;
          }
          onDirSaved?.(picked.path);
        }
        setPending(null);
        await task.run();
      } finally {
        setBusy(false);
      }
    },
    [pending, busy, onToast, t, cancel, onDirSaved],
  );

  const dialog = pending ? (
    <ConfirmDialog
      lang={lang}
      title={t('dlg.engineInstallDir.title')}
      body={t('dlg.engineInstallDir.body', { engine: pending.engine })}
      onClose={cancel}
      actions={[
        { label: t('c.cancel'), kind: 'ghost', disabled: busy, onClick: cancel },
        { label: t('dlg.engineInstallDir.default'), kind: 'ghost', disabled: busy, onClick: () => void proceed(false) },
        { label: t('dlg.engineInstallDir.choose'), kind: 'amber', disabled: busy, onClick: () => void proceed(true) },
      ]}
    />
  ) : null;

  return { askBeforeInstall, dialog };
}
