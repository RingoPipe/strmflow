import React, {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from 'react';
import { useConfirm } from '../components/UiPrimitives';

export interface UnsavedGuardOptions {
  /** Human-readable panel name used in the default confirmation message (e.g. '系统设置'). */
  label?: string;
  /** Custom dialog title. Defaults to '离开当前页面？'. */
  title?: string;
  /** Custom dialog message. Defaults to `${label}中有未保存的修改。如果现在切换页面，这些修改将会丢失。`. */
  message?: string;
  /** Custom confirm button label. Defaults to '放弃修改并离开'. */
  confirmLabel?: string;
  /** Custom cancel button label. Defaults to '留在当前页'. */
  cancelLabel?: string;
  /** Whether the confirm button uses danger styling. Defaults to true. */
  danger?: boolean;
}

interface GuardEntry {
  dirty: boolean;
  options: UnsavedGuardOptions;
}

interface UnsavedChangesContextValue {
  hasUnsavedChanges: boolean;
  setGuard: (id: string, dirty: boolean, options: UnsavedGuardOptions) => void;
  removeGuard: (id: string) => void;
  confirmLeave: () => Promise<boolean>;
}

const UnsavedChangesContext = createContext<UnsavedChangesContextValue | null>(null);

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
        opts.message ??
        `${panelLabel}中有未保存的修改。如果现在切换页面，这些修改将会丢失。`,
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

  return (
    <UnsavedChangesContext.Provider value={value}>
      {children}
    </UnsavedChangesContext.Provider>
  );
}

export function useUnsavedChanges(): {
  hasUnsavedChanges: boolean;
  confirmLeave: () => Promise<boolean>;
} {
  const ctx = useContext(UnsavedChangesContext);
  if (!ctx) {
    throw new Error('useUnsavedChanges must be used within an UnsavedChangesProvider');
  }
  return {
    hasUnsavedChanges: ctx.hasUnsavedChanges,
    confirmLeave: ctx.confirmLeave,
  };
}

/**
 * Registers a panel's dirty state with the nearest UnsavedChangesProvider.
 * When rendered standalone outside UnsavedChangesProvider (e.g. in isolated unit tests),
 * falls back to registering a local beforeunload listener while dirty.
 */
export function useUnsavedChangesGuard(
  isDirty: boolean,
  options: UnsavedGuardOptions = {}
): void {
  const ctx = useContext(UnsavedChangesContext);
  const setGuard = ctx?.setGuard;
  const removeGuard = ctx?.removeGuard;
  const hasProvider = ctx !== null;
  const guardId = useId();
  const { label, title, message, confirmLabel, cancelLabel, danger } = options;

  useEffect(() => {
    if (!setGuard) return;
    setGuard(guardId, isDirty, {
      label,
      title,
      message,
      confirmLabel,
      cancelLabel,
      danger,
    });
  }, [setGuard, guardId, isDirty, label, title, message, confirmLabel, cancelLabel, danger]);

  useEffect(() => {
    if (!removeGuard) return;
    return () => {
      removeGuard(guardId);
    };
  }, [removeGuard, guardId]);

  // Standalone fallback when no UnsavedChangesProvider is mounted
  useEffect(() => {
    if (hasProvider || !isDirty) return;
    const handleBeforeUnload = (e: BeforeUnloadEvent) => {
      e.preventDefault();
      e.returnValue = '';
    };
    window.addEventListener('beforeunload', handleBeforeUnload);
    return () => {
      window.removeEventListener('beforeunload', handleBeforeUnload);
    };
  }, [hasProvider, isDirty]);
}
