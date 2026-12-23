import { useState } from 'react';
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
    setRefreshingRclone(true);
    try {
      const res = await integrationsApi.actionRcloneFullRefresh();
      notify('success', res.results.join(' | '));
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setRefreshingRclone(false);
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
    try {
      const res = await integrationsApi.testRclone(rc);
      notify('success', res.message);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
  };

  const deleteRclone = async (idx: number, rc: RcloneTarget) => {
    if (
      !(await confirmDialog({
        title: '删除 Rclone 实例',
        message: `删除 Rclone「${rc.name}」？`,
        confirmLabel: '确认删除',
      }))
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
