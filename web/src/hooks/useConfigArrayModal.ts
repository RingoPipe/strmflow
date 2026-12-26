import { useCallback, useEffect, useRef, useState } from 'react';
import {
  applyModalSaveToList,
  handleConfigArraySaveError,
  removeListItemAt,
  validateConfigArrayItem,
} from './config-array-modal/helpers';
import type {
  ConfigArrayModalState,
  FieldValidationErrors,
  UseConfigArrayModalOptions,
} from './config-array-modal/types';
import { useModalEditingState } from './config-array-modal/useModalEditingState';

export type { ConfigArrayModalState, FieldValidationErrors };

export function useConfigArrayModal<T>({
  items,
  onSaveList,
  validate,
  validateFields,
  onSuccess,
  onError,
  successMessage,
}: UseConfigArrayModalOptions<T>) {
  const [saving, setSaving] = useState(false);
  const savingRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const {
    editing,
    editingRef,
    fieldErrors,
    setFieldErrors,
    clearFieldError,
    setEditing,
    openCreate,
    openEdit,
    close,
    resetEditing,
    updateItem,
    isDirty,
  } = useModalEditingState<T>(savingRef);

  const save = useCallback(async (): Promise<boolean> => {
    const current = editingRef.current;
    if (!mountedRef.current || !current || savingRef.current) return false;
    const isEditing = current.idx >= 0;

    const validation = validateConfigArrayItem(current.item, isEditing, validateFields, validate);
    if (!validation.valid) {
      if (validation.fieldErrors) {
        setFieldErrors(validation.fieldErrors);
      }
      if (validation.errorMessage) {
        onError?.(validation.errorMessage);
      }
      return false;
    }

    setFieldErrors({});
    const nextList = applyModalSaveToList(items, current);

    savingRef.current = true;
    setSaving(true);
    try {
      await onSaveList(nextList);
      if (!mountedRef.current) {
        return true;
      }
      resetEditing();
      if (successMessage) {
        onSuccess?.(successMessage);
      }
      return true;
    } catch (e: unknown) {
      if (!mountedRef.current) {
        return false;
      }
      return handleConfigArraySaveError(e, onError);
    } finally {
      savingRef.current = false;
      if (mountedRef.current) {
        setSaving(false);
      }
    }
  }, [
    editingRef,
    items,
    onError,
    onSaveList,
    onSuccess,
    resetEditing,
    setFieldErrors,
    successMessage,
    validate,
    validateFields,
  ]);

  const removeAt = useCallback(
    async (idx: number): Promise<boolean> => {
      if (!mountedRef.current) return false;
      const nextList = removeListItemAt(items, idx);
      try {
        await onSaveList(nextList);
        return true;
      } catch (e: unknown) {
        if (!mountedRef.current) {
          return false;
        }
        return handleConfigArraySaveError(e, onError);
      }
    },
    [items, onError, onSaveList]
  );

  return {
    editing,
    setEditing,
    isEditing: Boolean(editing && editing.idx >= 0),
    isDirty,
    saving,
    fieldErrors,
    clearFieldError,
    openCreate,
    openEdit,
    close,
    updateItem,
    save,
    removeAt,
  };
}
