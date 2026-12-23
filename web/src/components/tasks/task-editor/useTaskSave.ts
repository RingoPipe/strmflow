import { type Dispatch, type MutableRefObject, type SetStateAction, useState } from 'react';
import { tasksApi } from '../../../api/tasks';
import { focusFirstInvalidControl } from '../../../hooks/useFieldErrors';
import { refreshTasksDomain } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import type { CloudStatusRule } from '../../../types/config';
import type { SyncTask } from '../../../types/tasks';
import { getErrorMessage } from '../../../utils/error';
import type { TaskEditTab } from '../taskFormHelpers';
import {
  TASK_FIELD_TAB_MAP,
  type TaskFieldErrors,
  getValidationToastMessage,
  validateTaskFields,
} from '../taskValidation';

export interface UseTaskSaveParams {
  editingRef: MutableRefObject<SyncTask | null>;
  mountChecksRef: MutableRefObject<CloudStatusRule[]>;
  savingRef: MutableRefObject<boolean>;
  setFieldErrors: Dispatch<SetStateAction<TaskFieldErrors>>;
  setEditTab: Dispatch<SetStateAction<TaskEditTab>>;
  clearDraft: () => void;
}

function scheduleFocusFirstInvalidControl() {
  if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
    window.requestAnimationFrame(() => focusFirstInvalidControl());
  } else {
    focusFirstInvalidControl();
  }
}

export function useTaskSave({
  editingRef,
  mountChecksRef,
  savingRef,
  setFieldErrors,
  setEditTab,
  clearDraft,
}: UseTaskSaveParams) {
  const [saving, setSaving] = useState(false);

  const saveEditing = async () => {
    const current = editingRef.current;
    if (!current || savingRef.current) return;
    const nextErrors = validateTaskFields(current, mountChecksRef.current);
    const errorKeys = Object.keys(nextErrors) as (keyof TaskFieldErrors)[];
    if (errorKeys.length > 0) {
      setFieldErrors(nextErrors);
      setEditTab(TASK_FIELD_TAB_MAP[errorKeys[0]]);
      notify('error', getValidationToastMessage(nextErrors, errorKeys[0]));
      scheduleFocusFirstInvalidControl();
      return;
    }
    setFieldErrors({});
    savingRef.current = true;
    setSaving(true);
    try {
      if (current.id) await tasksApi.updateTask(current.id, current);
      else await tasksApi.createTask(current);
      clearDraft();
      notify('success', '同步任务已保存');
      await refreshTasksDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  return {
    saving,
    saveEditing,
  };
}
