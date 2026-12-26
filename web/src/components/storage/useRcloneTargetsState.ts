import { useEffect, useRef, useState } from 'react';
import type { AppConfig, RcloneTarget } from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import {
  createDefaultRcloneTarget,
  isValidHttpUrl,
  removeItemAt,
  toggleItemEnabledAt,
} from './storageHelpers';

interface UseRcloneTargetsStateArgs {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useRcloneTargetsState({ config, onSaveConfig }: UseRcloneTargetsStateArgs) {
  const confirmDialog = useConfirm();
  const [refreshingRclone, setRefreshingRclone] = useState(false);
  const [testingRclone, setTestingRclone] = useState(false);
  const [testingRcloneId, setTestingRcloneId] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const refreshingRef = useRef(false);
  const testingRef = useRef(false);
  const deletingRef = useRef(false);
  const togglingRef = useRef(false);
  const refreshAbortRef = useRef<AbortController | null>(null);
  const testAbortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      refreshAbortRef.current?.abort();
      refreshAbortRef.current = null;
      testAbortRef.current?.abort();
      testAbortRef.current = null;
    };
  }, []);

  const cancelTestRclone = () => {
    testAbortRef.current?.abort();
    testAbortRef.current = null;
    testingRef.current = false;
    if (mountedRef.current) {
      setTestingRclone(false);
      setTestingRcloneId(null);
    }
  };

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
      host: !item.host.trim()
        ? '请填写 RC 地址'
        : !isValidHttpUrl(item.host)
          ? '请填写有效的 http:// 或 https:// 地址'
          : undefined,
    }),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: 'Rclone 实例已保存',
  });

  const refreshAllRclone = async () => {
    if (refreshingRef.current) return;
    const controller = new AbortController();
    refreshAbortRef.current = controller;
    refreshingRef.current = true;
    setRefreshingRclone(true);
    try {
      const res = await integrationsApi.actionRcloneFullRefresh({ signal: controller.signal });
      if (mountedRef.current && !controller.signal.aborted) {
        const results = Array.isArray(res?.results) ? res.results : [];
        notify('success', results.join(' | ') || 'Rclone 缓存刷新完成');
      }
    } catch (e: unknown) {
      const isAbort =
        controller.signal.aborted || (e instanceof DOMException && e.name === 'AbortError');
      if (!isAbort && mountedRef.current) {
        notify('error', getErrorMessage(e));
      }
    } finally {
      if (refreshAbortRef.current === controller) {
        refreshAbortRef.current = null;
      }
      refreshingRef.current = false;
      if (mountedRef.current) {
        setRefreshingRclone(false);
      }
    }
  };

  const openAddRclone = () => {
    cancelTestRclone();
    setEditRc({ idx: -1, item: createDefaultRcloneTarget() });
  };

  const openEditRclone = (idx: number, rc: RcloneTarget) => {
    cancelTestRclone();
    setEditRc({ idx, item: structuredClone(rc) });
  };

  const closeRcloneModal = () => {
    cancelTestRclone();
    setEditRc(null);
  };

  const toggleRclone = async (idx: number, enabled: boolean) => {
    if (togglingRef.current) return;
    togglingRef.current = true;
    try {
      await runMutation(
        () =>
          onSaveConfig({
            ...config,
            rclone_targets: toggleItemEnabledAt(config.rclone_targets, idx, enabled),
          }),
        notify
      );
    } finally {
      togglingRef.current = false;
    }
  };

  const testRclone = async (rc: RcloneTarget) => {
    if (testingRef.current) return;
    const controller = new AbortController();
    testAbortRef.current = controller;
    testingRef.current = true;
    setTestingRclone(true);
    setTestingRcloneId(rc.id);
    try {
      const res = await integrationsApi.testRclone(rc, { signal: controller.signal });
      if (mountedRef.current && !controller.signal.aborted) {
        notify('success', res?.message || 'Rclone 连接正常');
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
        testingRef.current = false;
        if (mountedRef.current) {
          setTestingRclone(false);
          setTestingRcloneId(null);
        }
      }
    }
  };

  const deleteRclone = async (idx: number, rc: RcloneTarget) => {
    if (deletingRef.current) return;
    deletingRef.current = true;
    try {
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
    } finally {
      deletingRef.current = false;
    }
  };

  return {
    editRc,
    setEditRc,
    editRcDirty,
    savingRc,
    testingRclone,
    testingRcloneId,
    rcFieldErrors,
    saveRcloneItem,
    openAddRclone,
    openEditRclone,
    closeRcloneModal,
    toggleRclone,
    testRclone,
    deleteRclone,
    refreshingRclone,
    refreshAllRclone,
  };
}
