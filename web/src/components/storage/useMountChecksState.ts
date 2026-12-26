import { useEffect, useRef, useState } from 'react';
import type { AppConfig, CloudStatusRule } from '../../types/config';
import type { SyncTask } from '../../types/tasks';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import {
  createDefaultMountCheck,
  getBoundMountTaskNames,
  isValidHttpUrl,
  removeItemAt,
  toggleItemEnabledAt,
} from './storageHelpers';

interface UseMountChecksStateArgs {
  config: AppConfig;
  tasks: SyncTask[];
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useMountChecksState({ config, tasks, onSaveConfig }: UseMountChecksStateArgs) {
  const confirmDialog = useConfirm();
  const [testingMountId, setTestingMountId] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const testingRef = useRef(false);
  const deletingRef = useRef(false);
  const togglingRef = useRef(false);
  const testAbortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      testAbortRef.current?.abort();
      testAbortRef.current = null;
    };
  }, []);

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
      sign_file_url:
        item.sign_file_url.trim() && !isValidHttpUrl(item.sign_file_url)
          ? '请填写有效的 http:// 或 https:// 地址'
          : undefined,
    }),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: '掉盘检测规则已保存',
  });

  const openAddMount = () => {
    setEditMount({ idx: -1, item: createDefaultMountCheck() });
  };

  const openEditMount = (idx: number, mount: CloudStatusRule) => {
    setEditMount({ idx, item: structuredClone(mount) });
  };

  const toggleMount = async (idx: number, enabled: boolean) => {
    if (togglingRef.current) return;
    togglingRef.current = true;
    try {
      if (!enabled) {
        const mount = config.mount_checks[idx];
        const boundTaskNames = mount ? getBoundMountTaskNames(tasks, mount.id) : [];
        if (boundTaskNames.length > 0) {
          const label = mount?.name ? `「${mount.name}」` : '';
          const confirmed = await confirmDialog({
            title: '禁用掉盘检测',
            message: `掉盘检测${label}当前正被以下同步任务绑定：${boundTaskNames.join('、')}。\n禁用后，这些任务的同步执行将被安全拦截并中止，确定要继续禁用吗？`,
            confirmLabel: '确认禁用',
          });
          if (!confirmed || !mountedRef.current) {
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
    } finally {
      togglingRef.current = false;
    }
  };

  const testMount = async (mount: CloudStatusRule) => {
    if (testingRef.current) return;
    const controller = new AbortController();
    testAbortRef.current = controller;
    testingRef.current = true;
    setTestingMountId(mount.id);
    try {
      const res = await integrationsApi.testMountCheck(mount, { signal: controller.signal });
      if (mountedRef.current && !controller.signal.aborted) {
        notify('success', res?.message || '探活正常');
      }
    } catch (e: unknown) {
      const isAbort =
        controller.signal.aborted || (e instanceof DOMException && e.name === 'AbortError');
      if (!isAbort && mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      if (testAbortRef.current === controller) {
        testAbortRef.current = null;
      }
      testingRef.current = false;
      if (mountedRef.current) {
        setTestingMountId(null);
      }
    }
  };

  const deleteMount = async (idx: number) => {
    if (deletingRef.current) return;
    deletingRef.current = true;
    try {
      const mount = config.mount_checks[idx];
      const label = mount?.name ? `「${mount.name}」` : '';
      const boundTaskNames = mount ? getBoundMountTaskNames(tasks, mount.id) : [];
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
        })) ||
        !mountedRef.current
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
    } finally {
      deletingRef.current = false;
    }
  };

  return {
    editMount,
    setEditMount,
    editMountDirty,
    savingMount,
    testingMountId,
    mountFieldErrors,
    saveMountItem,
    openAddMount,
    openEditMount,
    toggleMount,
    testMount,
    deleteMount,
  };
}
