import type * as Dialog from '@radix-ui/react-dialog';
import { useCallback, useEffect, useLayoutEffect, useRef } from 'react';
import { useUnsavedChangesGuard } from '../../../hooks/useUnsavedChangesGuard';
import { type ConfirmOptions, useOptionalConfirm } from '../confirmContext';
import { DEFAULT_DIRTY_CONFIRM } from './types';

interface UseModalControllerOptions {
  open: boolean;
  title: string;
  dirty: boolean;
  busy: boolean;
  dirtyConfirm?: Partial<ConfirmOptions>;
  onClose: () => void;
  onEscapeKeyDown?: (event: KeyboardEvent) => void;
}

type PointerDownOutsideHandler = NonNullable<Dialog.DialogContentProps['onPointerDownOutside']>;

export function useModalController({
  open,
  title,
  dirty,
  busy,
  dirtyConfirm,
  onClose,
  onEscapeKeyDown,
}: UseModalControllerOptions) {
  const confirmDialog = useOptionalConfirm();
  const confirmingRef = useRef(false);
  const mountedRef = useRef(true);
  const openRef = useRef(open);
  const onCloseRef = useRef(onClose);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const prevOpenRef = useRef(false);

  if (open && !prevOpenRef.current) {
    const active = typeof document !== 'undefined' ? document.activeElement : null;
    previousFocusRef.current =
      active instanceof HTMLElement &&
      active !== document.body &&
      !contentRef.current?.contains(active)
        ? active
        : null;
  }

  useLayoutEffect(() => {
    prevOpenRef.current = open;
    openRef.current = open;
  }, [open]);

  useLayoutEffect(() => {
    onCloseRef.current = onClose;
  }, [onClose]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (openRef.current) {
        const target = previousFocusRef.current;
        previousFocusRef.current = null;
        if (target && target.isConnected && typeof document !== 'undefined') {
          const active = document.activeElement;
          if (!active || active === document.body) {
            target.focus();
          }
        }
      }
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
      onCloseRef.current();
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
        if (!mountedRef.current || !openRef.current) return;
        if (confirmed) {
          onCloseRef.current();
        } else if (contentRef.current && !contentRef.current.contains(document.activeElement)) {
          contentRef.current.focus();
        }
      },
      () => {
        confirmingRef.current = false;
      }
    );
  }, [busy, confirmDialog, dirty, dirtyConfirm]);

  const handleOpenAutoFocus = useCallback(() => {
    const active = document.activeElement;
    if (
      !previousFocusRef.current &&
      active instanceof HTMLElement &&
      active !== document.body &&
      !contentRef.current?.contains(active)
    ) {
      previousFocusRef.current = active;
    }
  }, []);

  const handleCloseAutoFocus = useCallback((event: Event) => {
    const target = previousFocusRef.current;
    previousFocusRef.current = null;
    if (target && target.isConnected) {
      event.preventDefault();
      target.focus();
    }
  }, []);

  const handleEscapeKeyDown = useCallback(
    (event: KeyboardEvent) => {
      onEscapeKeyDown?.(event);
      if (event.defaultPrevented) return;
      event.preventDefault();
      requestClose();
    },
    [onEscapeKeyDown, requestClose]
  );

  const handlePointerDownOutside: PointerDownOutsideHandler = useCallback(
    (event) => {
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
    },
    [requestClose]
  );

  return {
    contentRef,
    requestClose,
    handleOpenAutoFocus,
    handleCloseAutoFocus,
    handleEscapeKeyDown,
    handlePointerDownOutside,
  };
}
