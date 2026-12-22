import { useState } from 'react';
import type { AlistTarget, AppConfig, CloudStatusRule, RcloneTarget } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import {
  createDefaultAlistTarget,
  createDefaultMountCheck,
  createDefaultRcloneTarget,
  removeItemAt,
  toggleItemEnabledAt,
  type StorageTabKey,
} from './storageHelpers';

interface UseStoragePanelArgs {
  config: AppConfig;
  tasks?: SyncTask[];
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useStoragePanel({ config, tasks = [], onSaveConfig }: UseStoragePanelArgs) {
  const [tab, setTab] = useState<StorageTabKey>('rclone');
  const confirmDialog = useConfirm();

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

  const {
    editing: editAl,
    setEditing: setEditAl,
    isDirty: editAlDirty,
    saving: savingAl,
    fieldErrors: alFieldErrors,
    save: saveAlistItem,
  } = useConfigArrayModal<AlistTarget>({
    items: config.alist_targets,
    onSaveList: (list) => onSaveConfig({ ...config, alist_targets: list }),
    validateFields: (item, isEditing) => ({
      name: !item.name.trim() ? '请填写名称' : undefined,
      host: !item.host.trim() ? '请填写 Alist 地址' : undefined,
      token: !isEditing && !item.token.trim() ? '请填写管理 Token' : undefined,
    }),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: 'Alist 实例已保存',
  });

  const {
    editing: editMount,
    setEditing: setEditMount,
    isDirty: editMountDirty,
    saving: savingMount,
    fieldErrors: mountFieldErrors,
    save: saveMountItem,
  } = useConfigArrayModal<CloudStatusRule>({
    items: config.mount_checks,
    onSaveList: (list) => onSaveConfig({ ...config, mount_checks: list }),
    validateFields: (item) => ({
      name: !item.name.trim() ? '请填写配置组名称' : undefined,
    }),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: '掉盘检测规则已保存',
  });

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
  const [refreshingRclone, setRefreshingRclone] = useState(false);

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

  useUnsavedChangesGuard(isDirty, { label: '挂载与缓存' });

  const saveSharedRegex = async () => {
    setSaving(true);
    try {
      await runSave(() => onSaveConfig({ ...config, rclone_shared_mappings: sharedRegex }));
      notify('success', '共享正则已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSaving(false);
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

  const openAddAlist = () => {
    setEditAl({ idx: -1, item: createDefaultAlistTarget() });
  };

  const openEditAlist = (idx: number, al: AlistTarget) => {
    setEditAl({ idx, item: structuredClone(al) });
  };

  const toggleAlist = async (idx: number, enabled: boolean) => {
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          alist_targets: toggleItemEnabledAt(config.alist_targets, idx, enabled),
        }),
      notify
    );
  };

  const testAlist = async (al: AlistTarget) => {
    try {
      const res = await integrationsApi.testAlist(al);
      notify('success', res.message);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
  };

  const deleteAlist = async (idx: number, al: AlistTarget) => {
    if (
      !(await confirmDialog({
        title: '删除 Alist 实例',
        message: `删除 Alist「${al.name}」？`,
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          alist_targets: removeItemAt(config.alist_targets, idx),
        }),
      notify
    );
  };

  const openAddMount = () => {
    setEditMount({ idx: -1, item: createDefaultMountCheck() });
  };

  const openEditMount = (idx: number, mount: CloudStatusRule) => {
    setEditMount({ idx, item: structuredClone(mount) });
  };

  const getBoundTaskNames = (ruleId: string): string[] => {
    const trimmedId = ruleId.trim();
    if (!trimmedId) return [];
    return tasks
      .filter((task) => (task.mount_check_group_id || '').trim() === trimmedId)
      .map((task) => task.name.trim() || task.id);
  };

  const toggleMount = async (idx: number, enabled: boolean) => {
    if (!enabled) {
      const mount = config.mount_checks[idx];
      const boundTaskNames = mount ? getBoundTaskNames(mount.id) : [];
      if (boundTaskNames.length > 0) {
        const label = mount?.name ? `「${mount.name}」` : '';
        const confirmed = await confirmDialog({
          title: '禁用掉盘检测',
          message: `掉盘检测${label}当前正被以下同步任务绑定：${boundTaskNames.join('、')}。\n禁用后，这些任务的同步执行将被安全拦截并中止，确定要继续禁用吗？`,
          confirmLabel: '确认禁用',
        });
        if (!confirmed) {
          return;
        }
      }
    }
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          mount_checks: toggleItemEnabledAt(config.mount_checks, idx, enabled),
        }),
      notify
    );
  };

  const testMount = async (mount: CloudStatusRule) => {
    try {
      const res = await integrationsApi.testMountCheck(mount);
      notify('success', res.message);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
  };

  const deleteMount = async (idx: number) => {
    const mount = config.mount_checks[idx];
    const label = mount?.name ? `「${mount.name}」` : '';
    const boundTaskNames = mount ? getBoundTaskNames(mount.id) : [];
    if (boundTaskNames.length > 0) {
      notify(
        'error',
        `无法删除掉盘检测${label}，当前仍被以下同步任务绑定：${boundTaskNames.join('、')}。请先在同步任务中解除绑定后再删除。`
      );
      return;
    }
    if (
      !(await confirmDialog({
        title: '删除掉盘检测',
        message: `删除掉盘检测${label}？`,
        confirmLabel: '确认删除',
      }))
    ) {
      return;
    }
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          mount_checks: removeItemAt(config.mount_checks, idx),
        }),
      notify
    );
  };

  return {
    tab,
    setTab,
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
    editAl,
    setEditAl,
    editAlDirty,
    savingAl,
    alFieldErrors,
    saveAlistItem,
    openAddAlist,
    openEditAlist,
    toggleAlist,
    testAlist,
    deleteAlist,
    editMount,
    setEditMount,
    editMountDirty,
    savingMount,
    mountFieldErrors,
    saveMountItem,
    openAddMount,
    openEditMount,
    toggleMount,
    testMount,
    deleteMount,
    sharedRegex,
    setSharedRegex,
    isDirty,
    reset,
    saving,
    saveSharedRegex,
    refreshingRclone,
    refreshAllRclone,
  };
}
