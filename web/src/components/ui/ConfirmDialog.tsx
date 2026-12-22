import React, { createContext, useCallback, useContext, useEffect, useRef, useState } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { AlertTriangle, X } from 'lucide-react';
import { btnDangerSolidCls, btnPrimaryCls, btnSecondaryCls } from './styles';
import { registerSessionResetHandler } from '../../stores/sessionResetRegistry';

export interface ConfirmOptions {
  title?: string;
  headingLevel?: 'h2' | 'h3' | 'h4';
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
}

export function ConfirmDialog({
  open,
  title = '确认操作',
  headingLevel = 'h2',
  message,
  confirmLabel = '确认',
  cancelLabel = '取消',
  danger = true,
  onConfirm,
  onCancel,
  onCloseAutoFocus,
}: {
  open: boolean;
  title?: string;
  headingLevel?: 'h2' | 'h3' | 'h4';
  message: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
  onConfirm: () => void;
  onCancel: () => void;
  onCloseAutoFocus?: (event: Event) => void;
}) {
  const HeadingTag = headingLevel;
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) onCancel();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-[60] flex items-center justify-center bg-surface-scrim/50 dark:bg-surface-scrim/70 backdrop-blur-[2px] p-4 data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out">
          <Dialog.Content
            aria-modal="true"
            onCloseAutoFocus={onCloseAutoFocus}
            onEscapeKeyDown={(event) => {
              event.preventDefault();
              onCancel();
            }}
            onPointerDownOutside={(event) => {
              event.preventDefault();
              onCancel();
            }}
            className="w-full max-w-md flex flex-col rounded-xl border border-border-default surface-elevated text-ink-primary shadow-modal overflow-hidden focus:outline-none data-[state=open]:animate-modal-content-in data-[state=closed]:animate-modal-content-out"
          >
            <div className="flex items-center justify-between px-5 py-3.5 border-b border-border-subtle">
              <div className="flex items-center gap-2.5 min-w-0">
                <span
                  aria-hidden="true"
                  className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-lg ${
                    danger
                      ? 'bg-surface-danger text-ink-danger'
                      : 'bg-surface-subtle text-ink-primary'
                  }`}
                >
                  <AlertTriangle className="h-4 w-4" />
                </span>
                <Dialog.Title asChild>
                  <HeadingTag className="text-sm font-semibold tracking-tight text-ink-primary truncate">
                    {title}
                  </HeadingTag>
                </Dialog.Title>
              </div>
              <Dialog.Close asChild>
                <button
                  type="button"
                  aria-label="关闭确认弹窗"
                  className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:p-1.5 rounded-lg text-ink-muted hover:bg-black/[0.05] dark:hover:bg-white/[0.08] hover:text-ink-primary active:scale-95 transition-all duration-150"
                >
                  <X className="h-4 w-4" aria-hidden="true" />
                </button>
              </Dialog.Close>
            </div>
            <div className="p-5">
              <Dialog.Description className="text-[13.5px] leading-relaxed text-ink-secondary whitespace-pre-line break-words">
                {message}
              </Dialog.Description>
            </div>
            <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-border-subtle bg-surface-subtle/75">
              <button type="button" onClick={onCancel} className={btnSecondaryCls}>
                {cancelLabel}
              </button>
              <button
                type="button"
                onClick={onConfirm}
                className={danger ? btnDangerSolidCls : btnPrimaryCls}
              >
                {confirmLabel}
              </button>
            </div>
          </Dialog.Content>
        </Dialog.Overlay>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

type ConfirmFn = (options: ConfirmOptions | string) => Promise<boolean>;

const ConfirmContext = createContext<ConfirmFn | null>(null);

export function ConfirmProvider({ children }: { children: React.ReactNode }) {
  const [state, setState] = useState<(ConfirmOptions & { open: boolean }) | null>(null);
  const resolverRef = useRef<((value: boolean) => void) | null>(null);
  const triggerRef = useRef<HTMLElement | null>(null);

  const restoreFocus = useCallback(() => {
    const el = triggerRef.current;
    triggerRef.current = null;
    if (el && el.isConnected && typeof el.focus === 'function') {
      el.focus();
    }
  }, []);

  const settle = useCallback((result: boolean) => {
    const resolve = resolverRef.current;
    resolverRef.current = null;
    setState((prev) => (prev ? { ...prev, open: false } : null));
    if (resolve) resolve(result);
  }, []);

  const dismiss = useCallback(() => {
    const resolve = resolverRef.current;
    resolverRef.current = null;
    triggerRef.current = null;
    setState(null);
    if (resolve) resolve(false);
  }, []);

  useEffect(() => {
    return registerSessionResetHandler(dismiss);
  }, [dismiss]);

  useEffect(() => {
    return () => {
      if (resolverRef.current) {
        resolverRef.current(false);
        resolverRef.current = null;
      }
    };
  }, []);

  const confirmFn = useCallback<ConfirmFn>((options) => {
    if (resolverRef.current) {
      resolverRef.current(false);
      resolverRef.current = null;
    }
    triggerRef.current =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    const normalized: ConfirmOptions = typeof options === 'string' ? { message: options } : options;
    setState({ ...normalized, open: true });
    return new Promise<boolean>((resolve) => {
      resolverRef.current = resolve;
    });
  }, []);

  return (
    <ConfirmContext.Provider value={confirmFn}>
      {children}
      <ConfirmDialog
        open={Boolean(state?.open)}
        title={state?.title}
        headingLevel={state?.headingLevel}
        message={state?.message ?? ''}
        confirmLabel={state?.confirmLabel}
        cancelLabel={state?.cancelLabel}
        danger={state?.danger}
        onConfirm={() => settle(true)}
        onCancel={() => settle(false)}
        onCloseAutoFocus={(event) => {
          event.preventDefault();
          restoreFocus();
        }}
      />
    </ConfirmContext.Provider>
  );
}

// eslint-disable-next-line react-refresh/only-export-components
export function useOptionalConfirm(): ConfirmFn | null {
  return useContext(ConfirmContext);
}

export function useConfirm(): ConfirmFn {
  const ctx = useContext(ConfirmContext);
  if (!ctx) {
    throw new Error('useConfirm must be used within a ConfirmProvider');
  }
  return ctx;
}
