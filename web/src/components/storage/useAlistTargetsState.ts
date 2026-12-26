import { useEffect, useRef, useState } from 'react';
import type { AlistTarget, AppConfig } from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import {
  createDefaultAlistTarget,
  isValidHttpUrl,
  removeItemAt,
  toggleItemEnabledAt,
} from './storageHelpers';

interface UseAlistTargetsStateArgs {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useAlistTargetsState({ config, onSaveConfig }: UseAlistTargetsStateArgs) {
  const confirmDialog = useConfirm();
  const [testingAlist, setTestingAlist] = useState(false);
  const [testingAlistId, setTestingAlistId] = useState<string | null>(null);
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

  const cancelTestAlist = () => {
    testAbortRef.current?.abort();
    testAbortRef.current = null;
    testingRef.current = false;
    if (mountedRef.current) {
      setTestingAlist(false);
      setTestingAlistId(null);
    }
  };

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
      host: !item.host.trim()
        ? '请填写 Alist 地址'
        : !isValidHttpUrl(item.host)
          ? '请填写有效的 http:// 或 https:// 地址'
          : undefined,
      token: !isEditing && !item.token.trim() ? '请填写管理 Token' : undefined,
    }),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: 'Alist 实例已保存',
  });

  const openAddAlist = () => {
    cancelTestAlist();
    setEditAl({ idx: -1, item: createDefaultAlistTarget() });
  };

  const openEditAlist = (idx: number, al: AlistTarget) => {
    cancelTestAlist();
    setEditAl({ idx, item: structuredClone(al) });
  };

  const closeAlistModal = () => {
    cancelTestAlist();
    setEditAl(null);
  };

  const toggleAlist = async (idx: number, enabled: boolean) => {
    if (togglingRef.current) return;
    togglingRef.current = true;
    try {
      await runMutation(
        () =>
          onSaveConfig({
            ...config,
            alist_targets: toggleItemEnabledAt(config.alist_targets, idx, enabled),
          }),
        notify
      );
    } finally {
      togglingRef.current = false;
    }
  };

  const testAlist = async (al: AlistTarget) => {
    if (testingRef.current) return;
    const controller = new AbortController();
    testAbortRef.current = controller;
    testingRef.current = true;
    setTestingAlist(true);
    setTestingAlistId(al.id);
    try {
      const res = await integrationsApi.testAlist(al, { signal: controller.signal });
      if (mountedRef.current && !controller.signal.aborted) {
        notify('success', res?.message || 'Alist 连接正常');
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
          setTestingAlist(false);
          setTestingAlistId(null);
        }
      }
    }
  };

  const deleteAlist = async (idx: number, al: AlistTarget) => {
    if (deletingRef.current) return;
    deletingRef.current = true;
    try {
      if (
        !(await confirmDialog({
          title: '删除 Alist 实例',
          message: `删除 Alist「${al.name}」？`,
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
            alist_targets: removeItemAt(config.alist_targets, idx),
          }),
        notify
      );
    } finally {
      deletingRef.current = false;
    }
  };

  return {
    editAl,
    setEditAl,
    editAlDirty,
    savingAl,
    testingAlist,
    testingAlistId,
    alFieldErrors,
    saveAlistItem,
    openAddAlist,
    openEditAlist,
    closeAlistModal,
    toggleAlist,
    testAlist,
    deleteAlist,
  };
}
