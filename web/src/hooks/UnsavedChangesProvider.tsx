import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useConfirm } from '../components/ui/confirmContext';
import {
  UnsavedChangesContext,
  type GuardEntry,
  type UnsavedChangesContextValue,
  type UnsavedGuardOptions,
} from './useUnsavedChangesGuard';

export function UnsavedChangesProvider({ children }: { children: React.ReactNode }) {
  const confirmDialog = useConfirm();
  const guardsRef = useRef<Map<string, GuardEntry>>(new Map());
  const [hasUnsavedChanges, setHasUnsavedChanges] = useState(false);

  const recomputeDirty = useCallback(() => {
    let anyDirty = false;
    for (const entry of guardsRef.current.values()) {
      if (entry.dirty) {
        anyDirty = true;
        break;
      }
    }
    setHasUnsavedChanges((prev) => (prev === anyDirty ? prev : anyDirty));
  }, []);

  const setGuard = useCallback(
    (id: string, dirty: boolean, options: UnsavedGuardOptions) => {
      guardsRef.current.set(id, { dirty, options });
      recomputeDirty();
    },
    [recomputeDirty]
  );

  const removeGuard = useCallback(
    (id: string) => {
      if (guardsRef.current.delete(id)) {
        recomputeDirty();
      }
    },
    [recomputeDirty]
  );

  // Register a single window beforeunload listener while any guarded panel is dirty
  useEffect(() => {
    if (!hasUnsavedChanges) return;
    const handleBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = '';
    };
    window.addEventListener('beforeunload', handleBeforeUnload);
    return () => {
      window.removeEventListener('beforeunload', handleBeforeUnload);
    };
  }, [hasUnsavedChanges]);

  const confirmLeave = useCallback(async (): Promise<boolean> => {
    let dirtyEntry: GuardEntry | null = null;
    for (const entry of guardsRef.current.values()) {
      if (entry.dirty) {
        dirtyEntry = entry;
        break;
      }
    }
    if (!dirtyEntry) return true;

    const opts = dirtyEntry.options;
    const panelLabel = opts.label || '当前页面';
    return confirmDialog({
      title: opts.title ?? '离开当前页面？',
      message:
        opts.message ?? `${panelLabel}中有未保存的修改。如果现在切换页面，这些修改将会丢失。`,
      confirmLabel: opts.confirmLabel ?? '放弃修改并离开',
      cancelLabel: opts.cancelLabel ?? '留在当前页',
      danger: opts.danger ?? true,
    });
  }, [confirmDialog]);

  const value = useMemo<UnsavedChangesContextValue>(
    () => ({
      hasUnsavedChanges,
      setGuard,
      removeGuard,
      confirmLeave,
    }),
    [hasUnsavedChanges, setGuard, removeGuard, confirmLeave]
  );

  return <UnsavedChangesContext.Provider value={value}>{children}</UnsavedChangesContext.Provider>;
}
