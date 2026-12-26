import { useEffect, useRef, useState } from 'react';
import type { AppConfig, RcloneTarget } from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import { createDefaultRcloneTarget, removeItemAt, toggleItemEnabledAt } from './storageHelpers';

interface UseRcloneTargetsStateArgs {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useRcloneTargetsState({ config, onSaveConfig }: UseRcloneTargetsStateArgs) {
  const confirmDialog = useConfirm();
  const [refreshingRclone, setRefreshingRclone] = useState(false);
  const [testingRclone, setTestingRclone] = useState(false);
  const mountedRef = useRef(true);
  const refreshingRef = useRef(false);
  const testingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const {
    editing: editRc,
    setEditing: setEditRc,
    isDirty: editRcDirty,
    saving: savingRc,
    fieldErrors: rcFieldErrors,
    save: saveRcloneItem,
  } = useConfigArrayModal<RcloneTarget>({
    items: config.rclone_targets,
    onSaveList: (list) => onSaveConfig({ ...config, rclone_targets: list }),
    validateFields: (item) => ({
      name: !item.name.trim() ? '请填写实例名称' : undefined,
      host: !item.host.trim() ? '请填写 RC 地址' : undefined,
    }),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: 'Rclone 实例已保存',
  });

  const refreshAllRclone = async () => {
    if (refreshingRef.current) return;
    refreshingRef.current = true;
    setRefreshingRclone(true);
    try {
      const res = await integrationsApi.actionRcloneFullRefresh();
      if (mountedRef.current) {
        notify('success', res.results.join(' | '));
      }
    } catch (e: unknown) {
      if (mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      refreshingRef.current = false;
      if (mountedRef.current) {
        setRefreshingRclone(false);
      }
    }
  };

  const openAddRclone = () => {
    setEditRc({ idx: -1, item: createDefaultRcloneTarget() });
  };

  const openEditRclone = (idx: number, rc: RcloneTarget) => {
    setEditRc({ idx, item: structuredClone(rc) });
  };

  const toggleRclone = async (idx: number, enabled: boolean) => {
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          rclone_targets: toggleItemEnabledAt(config.rclone_targets, idx, enabled),
        }),
      notify
    );
  };

  const testRclone = async (rc: RcloneTarget) => {
    if (testingRef.current) return;
    testingRef.current = true;
    setTestingRclone(true);
    try {
      const res = await integrationsApi.testRclone(rc);
      if (mountedRef.current) {
        notify('success', res.message);
      }
    } catch (e: unknown) {
      if (mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      testingRef.current = false;
      if (mountedRef.current) {
        setTestingRclone(false);
      }
    }
  };

  const deleteRclone = async (idx: number, rc: RcloneTarget) => {
    if (
      !(await confirmDialog({
        title: '删除 Rclone 实例',
        message: `删除 Rclone「${rc.name}」？`,
        confirmLabel: '确认删除',
      })) ||
      !mountedRef.current
    ) {
      return;
    }
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          rclone_targets: removeItemAt(config.rclone_targets, idx),
        }),
      notify
    );
  };

  return {
    editRc,
    setEditRc,
    editRcDirty,
    savingRc,
    testingRclone,
    rcFieldErrors,
    saveRcloneItem,
    openAddRclone,
    openEditRclone,
    toggleRclone,
    testRclone,
    deleteRclone,
    refreshingRclone,
    refreshAllRclone,
  };
}
