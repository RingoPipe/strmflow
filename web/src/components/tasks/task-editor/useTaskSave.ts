import {
  type Dispatch,
  type MutableRefObject,
  type SetStateAction,
  useCallback,
  useEffect,
  useRef,
  useState,
} from 'react';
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

export function useTaskSave({
  editingRef,
  mountChecksRef,
  savingRef,
  setFieldErrors,
  setEditTab,
  clearDraft,
}: UseTaskSaveParams) {
  const [saving, setSaving] = useState(false);
  const mountedRef = useRef(true);
  const focusRafRef = useRef<number | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (
        focusRafRef.current !== null &&
        typeof window !== 'undefined' &&
        typeof window.cancelAnimationFrame === 'function'
      ) {
        window.cancelAnimationFrame(focusRafRef.current);
        focusRafRef.current = null;
      }
    };
  }, []);

  const scheduleFocusFirstInvalidControl = useCallback(() => {
    if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
      if (focusRafRef.current !== null && typeof window.cancelAnimationFrame === 'function') {
        window.cancelAnimationFrame(focusRafRef.current);
      }
      focusRafRef.current = window.requestAnimationFrame(() => {
        focusRafRef.current = null;
        if (mountedRef.current) {
          focusFirstInvalidControl();
        }
      });
    } else {
      focusFirstInvalidControl();
    }
  }, []);

  const saveEditing = useCallback(async () => {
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
      if (mountedRef.current) {
        clearDraft();
      }
      notify('success', '同步任务已保存');
      await Promise.resolve(refreshTasksDomain()).catch(() => undefined);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  }, [
    clearDraft,
    editingRef,
    mountChecksRef,
    savingRef,
    scheduleFocusFirstInvalidControl,
    setEditTab,
    setFieldErrors,
  ]);

  return {
    saving,
    saveEditing,
  };
}
