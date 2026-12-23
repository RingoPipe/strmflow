import type React from 'react';
import { useCallback, useMemo, useRef, useState } from 'react';
import { serializeNormalized } from '../useConfigDraft';
import { pruneChangedFieldErrors } from './helpers';
import type { ConfigArrayModalState, FieldValidationErrors } from './types';

export function useModalEditingState<T>(savingRef: React.MutableRefObject<boolean>) {
  const [editing, setEditingState] = useState<ConfigArrayModalState<T> | null>(null);
  const [baselineKey, setBaselineKey] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<FieldValidationErrors>({});

  const editingRef = useRef<ConfigArrayModalState<T> | null>(editing);
  editingRef.current = editing;

  const resetEditing = useCallback(() => {
    editingRef.current = null;
    setEditingState(null);
    setBaselineKey(null);
    setFieldErrors({});
  }, []);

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
  >(
    (updater) => {
      const prev = editingRef.current;
      const next = typeof updater === 'function' ? updater(prev) : updater;
      if (!next) {
        if (savingRef.current) return;
        resetEditing();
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
    },
    [resetEditing, savingRef]
  );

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
    resetEditing();
  }, [resetEditing, savingRef]);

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

  return {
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
  };
}
