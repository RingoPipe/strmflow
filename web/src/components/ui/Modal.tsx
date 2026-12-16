import React, { useCallback, useEffect, useRef } from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { X } from 'lucide-react';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { type ConfirmOptions, useOptionalConfirm } from './ConfirmDialog';

export interface ModalFooterActions {
  requestClose: () => void;
}

const DEFAULT_DIRTY_CONFIRM: Required<ConfirmOptions> = {
  title: '放弃未保存的修改？',
  message: '当前表单有未保存的修改，关闭后这些修改将会丢失。',
  confirmLabel: '放弃修改',
  cancelLabel: '继续编辑',
  danger: true,
};

export function Modal({
  open,
  title,
  widthCls = 'max-w-3xl',
  heightCls = '',
  subheader,
  onClose,
  closeLabel = '关闭弹窗',
  dirty = false,
  busy = false,
  dirtyConfirm,
  footer,
  children,
}: {
  open: boolean;
  title: string;
  widthCls?: string;
  heightCls?: string;
  subheader?: React.ReactNode;
  onClose: () => void;
  closeLabel?: string;
  dirty?: boolean;
  busy?: boolean;
  dirtyConfirm?: Partial<ConfirmOptions>;
  footer?: React.ReactNode | ((actions: ModalFooterActions) => React.ReactNode);
  children: React.ReactNode;
}) {
  const confirmDialog = useOptionalConfirm();
  const confirmingRef = useRef(false);
  const mountedRef = useRef(true);
  const contentRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useUnsavedChangesGuard(Boolean(open && dirty), {
    label: title,
    title: dirtyConfirm?.title,
    message: dirtyConfirm?.message,
    confirmLabel: dirtyConfirm?.confirmLabel,
    cancelLabel: dirtyConfirm?.cancelLabel,
    danger: dirtyConfirm?.danger,
  });

  const requestClose = useCallback(() => {
    if (busy || confirmingRef.current) return;
    if (!dirty || !confirmDialog) {
      onClose();
      return;
    }
    confirmingRef.current = true;
    void confirmDialog({
      title: dirtyConfirm?.title ?? DEFAULT_DIRTY_CONFIRM.title,
      message: dirtyConfirm?.message ?? DEFAULT_DIRTY_CONFIRM.message,
      confirmLabel: dirtyConfirm?.confirmLabel ?? DEFAULT_DIRTY_CONFIRM.confirmLabel,
      cancelLabel: dirtyConfirm?.cancelLabel ?? DEFAULT_DIRTY_CONFIRM.cancelLabel,
      danger: dirtyConfirm?.danger ?? DEFAULT_DIRTY_CONFIRM.danger,
    }).then(
      (confirmed) => {
        confirmingRef.current = false;
        if (!mountedRef.current) return;
        if (confirmed) {
          onClose();
        } else if (contentRef.current && !contentRef.current.contains(document.activeElement)) {
          contentRef.current.focus();
        }
      },
      () => {
        confirmingRef.current = false;
      }
    );
  }, [busy, confirmDialog, dirty, dirtyConfirm, onClose]);

  const resolvedFooter = typeof footer === 'function' ? footer({ requestClose }) : footer;

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) requestClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 flex items-end sm:items-center justify-center bg-surface-scrim/45 dark:bg-surface-scrim/65 backdrop-blur-[4px] p-2 sm:p-4 pt-[max(0.5rem,env(safe-area-inset-top,0px))] pb-[max(0.5rem,env(safe-area-inset-bottom,0px))] data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out">
          <Dialog.Content
            ref={contentRef}
            aria-modal="true"
            aria-describedby={undefined}
            onEscapeKeyDown={(event) => {
              event.preventDefault();
              requestClose();
            }}
            onPointerDownOutside={(event) => {
              const target = event.target as HTMLElement | null;
              if (
                target?.closest('[role="tooltip"]') ||
                target?.closest('[data-radix-popper-content-wrapper]')
              ) {
                event.preventDefault();
                return;
              }
              event.preventDefault();
              requestClose();
            }}
            className={`w-full ${widthCls} ${heightCls} max-h-[calc(100dvh-1rem-env(safe-area-inset-top,0px)-env(safe-area-inset-bottom,0px))] sm:max-h-[90dvh] flex flex-col rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-elevated text-slate-900 dark:text-zinc-100 shadow-modal overflow-hidden focus:outline-none data-[state=open]:animate-modal-content-in data-[state=closed]:animate-modal-content-out`}
          >
            <div className="shrink-0 flex items-center justify-between gap-2 px-4 sm:px-5 py-3 sm:py-3.5 border-b border-slate-200/80 dark:border-zinc-800/90">
              <Dialog.Title asChild>
                <h3 className="text-sm font-semibold tracking-tight text-slate-900 dark:text-zinc-100 min-w-0 truncate">
                  {title}
                </h3>
              </Dialog.Title>
              <button
                type="button"
                disabled={busy}
                aria-label={closeLabel}
                onClick={requestClose}
                className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:p-1.5 rounded-lg text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800 hover:text-ink-primary active:scale-95 disabled:opacity-40 disabled:pointer-events-none transition-all duration-150 shrink-0"
              >
                <X className="h-4 w-4" aria-hidden="true" />
              </button>
            </div>
            {subheader && (
              <div className="shrink-0 px-4 sm:px-5 pt-2.5 bg-surface-elevated">{subheader}</div>
            )}
            <div className="flex-1 min-w-0 min-h-0 overflow-y-auto overflow-x-hidden [scrollbar-gutter:stable] overscroll-contain p-4 sm:p-5">
              {children}
            </div>
            {resolvedFooter && (
              <div className="shrink-0 flex flex-wrap items-center justify-end gap-2 px-4 sm:px-5 py-3 border-t border-slate-200/80 dark:border-zinc-800/90 bg-surface-subtle/75">
                {resolvedFooter}
              </div>
            )}
          </Dialog.Content>
        </Dialog.Overlay>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
