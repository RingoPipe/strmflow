import { useCallback, useState } from 'react';
import { isAbortError, isUnauthorizedError } from '../api/client';
import { getErrorMessage } from '../utils/error';

export interface ConfigArrayModalState<T> {
  idx: number;
  item: T;
}

interface UseConfigArrayModalOptions<T> {
  items: T[];
  onSaveList: (nextList: T[]) => Promise<void>;
  validate?: (item: T, isEditing: boolean) => string | null | undefined;
  onSuccess?: (message: string) => void;
  onError?: (message: string) => void;
  successMessage?: string;
}

export function useConfigArrayModal<T>({
  items,
  onSaveList,
  validate,
  onSuccess,
  onError,
  successMessage,
}: UseConfigArrayModalOptions<T>) {
  const [editing, setEditing] = useState<ConfigArrayModalState<T> | null>(null);

  const openCreate = useCallback((initialItem: T) => {
    setEditing({ idx: -1, item: initialItem });
  }, []);

  const openEdit = useCallback((idx: number, item: T) => {
    setEditing({ idx, item });
  }, []);

  const close = useCallback(() => {
    setEditing(null);
  }, []);

  const updateItem = useCallback((updater: Partial<T> | ((prev: T) => T)) => {
    setEditing((prev) => {
      if (!prev) return prev;
      const nextItem =
        typeof updater === 'function'
          ? (updater as (curr: T) => T)(prev.item)
          : { ...prev.item, ...updater };
      return { ...prev, item: nextItem };
    });
  }, []);

  const save = useCallback(async (): Promise<boolean> => {
    if (!editing) return false;
    const isEditing = editing.idx >= 0;
    if (validate) {
      const validationError = validate(editing.item, isEditing);
      if (validationError) {
        onError?.(validationError);
        return false;
      }
    }
    const nextList = [...items];
    if (isEditing) {
      nextList[editing.idx] = editing.item;
    } else {
      nextList.push(editing.item);
    }
    try {
      await onSaveList(nextList);
      setEditing(null);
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
    }
  }, [editing, items, onError, onSaveList, onSuccess, successMessage, validate]);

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
    openCreate,
    openEdit,
    close,
    updateItem,
    save,
    removeAt,
  };
}
