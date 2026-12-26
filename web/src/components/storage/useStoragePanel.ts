import { useEffect, useRef, useState } from 'react';
import type { AppConfig } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import type { StorageTabKey } from './storageHelpers';
import { useAlistTargetsState } from './useAlistTargetsState';
import { useMountChecksState } from './useMountChecksState';
import { useRcloneTargetsState } from './useRcloneTargetsState';

interface UseStoragePanelArgs {
  config: AppConfig;
  tasks?: SyncTask[];
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useStoragePanel({ config, tasks = [], onSaveConfig }: UseStoragePanelArgs) {
  const [tab, setTab] = useState<StorageTabKey>('rclone');
  const rclone = useRcloneTargetsState({ config, onSaveConfig });
  const alist = useAlistTargetsState({ config, onSaveConfig });
  const mount = useMountChecksState({ config, tasks, onSaveConfig });

  const {
    draft: sharedRegex,
    setDraft: setSharedRegex,
    isDirty,
    reset,
    runSave,
  } = useConfigDraft(config.rclone_shared_mappings, {
    select: (rules) => rules || [],
  });
  const [saving, setSaving] = useState(false);
  const mountedRef = useRef(true);
  const savingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useUnsavedChangesGuard(isDirty, { label: '挂载与缓存' });

  const saveSharedRegex = async () => {
    if (savingRef.current) return;
    savingRef.current = true;
    setSaving(true);
    try {
      await runSave(() => onSaveConfig({ ...config, rclone_shared_mappings: sharedRegex }));
      if (mountedRef.current) {
        notify('success', '共享正则已保存');
      }
    } catch (e: unknown) {
      if (mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  };

  return {
    tab,
    setTab,
    ...rclone,
    ...alist,
    ...mount,
    sharedRegex,
    setSharedRegex,
    isDirty,
    reset,
    saving,
    saveSharedRegex,
  };
}
