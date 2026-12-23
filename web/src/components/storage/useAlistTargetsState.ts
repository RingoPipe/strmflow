import type { AlistTarget, AppConfig } from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { notify } from '../../stores/toastStore';
import { useConfirm } from '../ui/confirmContext';
import { getErrorMessage } from '../../utils/error';
import { runMutation } from '../../utils/runMutation';
import { createDefaultAlistTarget, removeItemAt, toggleItemEnabledAt } from './storageHelpers';

interface UseAlistTargetsStateArgs {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useAlistTargetsState({ config, onSaveConfig }: UseAlistTargetsStateArgs) {
  const confirmDialog = useConfirm();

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

  return {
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
  };
}
