import React from 'react';
import * as Dialog from '@radix-ui/react-dialog';
import { X } from 'lucide-react';

export function Modal({
  open = true,
  title,
  widthCls = 'max-w-3xl',
  onClose,
  closeLabel = '关闭弹窗',
  footer,
  children,
}: {
  open?: boolean;
  title: string;
  widthCls?: string;
  onClose: () => void;
  closeLabel?: string;
  footer?: React.ReactNode;
  children: React.ReactNode;
}) {
  return (
    <Dialog.Root
      open={open}
      onOpenChange={(nextOpen) => {
        if (!nextOpen) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="fixed inset-0 z-50 flex items-center justify-center bg-slate-950/45 dark:bg-black/65 backdrop-blur-[2px] p-4 data-[state=open]:animate-modal-overlay-in data-[state=closed]:animate-modal-overlay-out">
          <Dialog.Content
            aria-modal="true"
            aria-describedby={undefined}
            onEscapeKeyDown={(event) => {
              event.preventDefault();
              onClose();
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
              onClose();
            }}
            className={`w-full ${widthCls} max-h-[90vh] flex flex-col rounded-xl border border-slate-200/90 dark:border-zinc-800 surface-elevated text-slate-900 dark:text-zinc-100 shadow-modal overflow-hidden focus:outline-none data-[state=open]:animate-modal-content-in data-[state=closed]:animate-modal-content-out`}
          >
            <div className="flex items-center justify-between px-5 py-3.5 border-b border-slate-200/80 dark:border-zinc-800/90">
              <Dialog.Title asChild>
                <h3 className="text-sm font-semibold tracking-tight text-slate-900 dark:text-zinc-100">
                  {title}
                </h3>
              </Dialog.Title>
              <Dialog.Close asChild>
                <button
                  type="button"
                  aria-label={closeLabel}
                  className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:p-1.5 rounded-lg text-ink-muted hover:bg-slate-100 dark:hover:bg-zinc-800 hover:text-ink-primary active:scale-95 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 focus-visible:ring-offset-1 dark:focus-visible:ring-offset-zinc-900 transition-all duration-150"
                >
                  <X className="h-4 w-4" aria-hidden="true" />
                </button>
              </Dialog.Close>
            </div>
            <div className="flex-1 overflow-y-auto p-5">{children}</div>
            {footer && (
              <div className="flex items-center justify-end gap-2 px-5 py-3 border-t border-slate-200/80 dark:border-zinc-800/90 bg-slate-50/75 dark:bg-zinc-900/85">
                {footer}
              </div>
            )}
          </Dialog.Content>
        </Dialog.Overlay>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
