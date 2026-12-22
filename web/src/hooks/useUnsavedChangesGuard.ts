import { createContext, useContext, useEffect, useId } from 'react';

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

export interface GuardEntry {
  dirty: boolean;
  options: UnsavedGuardOptions;
}

export interface UnsavedChangesContextValue {
  hasUnsavedChanges: boolean;
  setGuard: (id: string, dirty: boolean, options: UnsavedGuardOptions) => void;
  removeGuard: (id: string) => void;
  confirmLeave: () => Promise<boolean>;
}

export const UnsavedChangesContext = createContext<UnsavedChangesContextValue | null>(null);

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
export function useUnsavedChangesGuard(isDirty: boolean, options: UnsavedGuardOptions = {}): void {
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
