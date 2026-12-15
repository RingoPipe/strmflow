import type React from 'react';
import { useCallback, useMemo, useRef, useState } from 'react';
import { isAbortError, isUnauthorizedError } from '../api/client';
import { getErrorMessage } from '../utils/error';
import { serializeNormalized } from './useConfigDraft';

export interface ConfigArrayModalState<T> {
  idx: number;
  item: T;
}

export type FieldValidationErrors = Record<string, string>;

interface UseConfigArrayModalOptions<T> {
  items: T[];
  onSaveList: (nextList: T[]) => Promise<void>;
  validate?: (item: T, isEditing: boolean) => string | null | undefined;
  validateFields?: (item: T, isEditing: boolean) => Partial<Record<string, string | undefined>>;
  onSuccess?: (message: string) => void;
  onError?: (message: string) => void;
  successMessage?: string;
}

function normalizeFieldErrors(
  raw: Partial<Record<string, string | undefined>>
): FieldValidationErrors {
  const next: FieldValidationErrors = {};
  for (const [key, value] of Object.entries(raw)) {
    if (value) {
      next[key] = value;
    }
  }
  return next;
}

function pruneChangedFieldErrors<T>(
  prevErrors: FieldValidationErrors,
  prevItem: T,
  nextItem: T
): FieldValidationErrors {
  const keys = Object.keys(prevErrors);
  if (keys.length === 0) return prevErrors;
  const prevRecord = prevItem as Record<string, unknown>;
  const nextRecord = nextItem as Record<string, unknown>;
  let changed = false;
  const remaining: FieldValidationErrors = {};
  for (const key of keys) {
    if (prevRecord[key] !== nextRecord[key]) {
      changed = true;
    } else {
      remaining[key] = prevErrors[key];
    }
  }
  return changed ? remaining : prevErrors;
}

export function useConfigArrayModal<T>({
  items,
  onSaveList,
  validate,
  validateFields,
  onSuccess,
  onError,
  successMessage,
}: UseConfigArrayModalOptions<T>) {
  const [editing, setEditingState] = useState<ConfigArrayModalState<T> | null>(null);
  const [baselineKey, setBaselineKey] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<FieldValidationErrors>({});
  const [saving, setSaving] = useState(false);

  const editingRef = useRef<ConfigArrayModalState<T> | null>(editing);
  editingRef.current = editing;
  const savingRef = useRef(false);

  const clearFieldError = useCallback((field: string) => {
    setFieldErrors((prev) => {
      if (!(field in prev)) return prev;
      const next = { ...prev };
      delete next[field];
      return next;
    });
  }, []);

  const setEditing = useCallback<
    React.Dispatch<React.SetStateAction<ConfigArrayModalState<T> | null>>
  >((updater) => {
    const prev = editingRef.current;
    const next = typeof updater === 'function' ? updater(prev) : updater;
    if (!next) {
      if (savingRef.current) return;
      editingRef.current = null;
      setEditingState(null);
      setBaselineKey(null);
      setFieldErrors({});
      return;
    }
    editingRef.current = next;
    if (!prev || prev.idx !== next.idx) {
      setBaselineKey(serializeNormalized(next.item));
      setFieldErrors({});
    } else {
      setFieldErrors((curr) => pruneChangedFieldErrors(curr, prev.item, next.item));
    }
    setEditingState(next);
  }, []);

  const openCreate = useCallback((initialItem: T) => {
    const nextState: ConfigArrayModalState<T> = { idx: -1, item: initialItem };
    editingRef.current = nextState;
    setEditingState(nextState);
    setBaselineKey(serializeNormalized(initialItem));
    setFieldErrors({});
  }, []);

  const openEdit = useCallback((idx: number, item: T) => {
    const nextState: ConfigArrayModalState<T> = { idx, item };
    editingRef.current = nextState;
    setEditingState(nextState);
    setBaselineKey(serializeNormalized(item));
    setFieldErrors({});
  }, []);

  const close = useCallback(() => {
    if (savingRef.current) return;
    editingRef.current = null;
    setEditingState(null);
    setBaselineKey(null);
    setFieldErrors({});
  }, []);

  const updateItem = useCallback(
    (updater: Partial<T> | ((prev: T) => T)) => {
      setEditing((prev) => {
        if (!prev) return prev;
        const nextItem =
          typeof updater === 'function'
            ? (updater as (curr: T) => T)(prev.item)
            : { ...prev.item, ...updater };
        return { ...prev, item: nextItem };
      });
    },
    [setEditing]
  );

  const isDirty = useMemo(() => {
    if (!editing || baselineKey === null) return false;
    return serializeNormalized(editing.item) !== baselineKey;
  }, [baselineKey, editing]);

  const save = useCallback(async (): Promise<boolean> => {
    const current = editingRef.current;
    if (!current || savingRef.current) return false;
    const isEditing = current.idx >= 0;

    if (validateFields) {
      const nextErrors = normalizeFieldErrors(validateFields(current.item, isEditing));
      if (Object.keys(nextErrors).length > 0) {
        setFieldErrors(nextErrors);
        if (validate) {
          const validationError = validate(current.item, isEditing);
          if (validationError) {
            onError?.(validationError);
          }
        }
        return false;
      }
    }

    if (validate) {
      const validationError = validate(current.item, isEditing);
      if (validationError) {
        onError?.(validationError);
        return false;
      }
    }

    setFieldErrors({});
    const nextList = [...items];
    if (isEditing) {
      nextList[current.idx] = current.item;
    } else {
      nextList.push(current.item);
    }

    savingRef.current = true;
    setSaving(true);
    try {
      await onSaveList(nextList);
      editingRef.current = null;
      setEditingState(null);
      setBaselineKey(null);
      setFieldErrors({});
      if (successMessage) {
        onSuccess?.(successMessage);
      }
      return true;
    } catch (e: unknown) {
      if (isAbortError(e) || isUnauthorizedError(e)) {
        return false;
      }
      if (onError) {
        onError(getErrorMessage(e));
        return false;
      }
      throw e;
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  }, [items, onError, onSaveList, onSuccess, successMessage, validate, validateFields]);

  const removeAt = useCallback(
    async (idx: number): Promise<boolean> => {
      const nextList = items.filter((_, i) => i !== idx);
      try {
        await onSaveList(nextList);
        return true;
      } catch (e: unknown) {
        if (isAbortError(e) || isUnauthorizedError(e)) {
          return false;
        }
        if (onError) {
          onError(getErrorMessage(e));
          return false;
        }
        throw e;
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
