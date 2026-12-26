import type React from 'react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { findAdjacentTabbable, findInitialFocusMenuItem } from './focusNavigation';

interface UsePopoverMenuFocusParams {
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  disabled?: boolean;
  onCloseAutoFocus?: (event: Event) => void;
}

export function usePopoverMenuFocus({
  open,
  onOpenChange,
  disabled = false,
  onCloseAutoFocus,
}: UsePopoverMenuFocusParams) {
  const isControlled = open !== undefined;
  const [internalOpen, setInternalOpen] = useState(false);
  const resolvedOpen = isControlled ? open : disabled ? false : internalOpen;
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const tabDirectionRef = useRef<1 | -1 | null>(null);

  useEffect(() => {
    if (disabled && !isControlled && internalOpen) {
      setInternalOpen(false);
      onOpenChange?.(false);
    }
  }, [disabled, isControlled, internalOpen, onOpenChange]);

  useEffect(() => {
    if (resolvedOpen) {
      tabDirectionRef.current = null;
    }
  }, [resolvedOpen]);

  useEffect(() => {
    return () => {
      tabDirectionRef.current = null;
    };
  }, []);

  const handleOpenChange = useCallback(
    (nextOpen: boolean) => {
      if (nextOpen) {
        tabDirectionRef.current = null;
      }
      if (!isControlled) {
        setInternalOpen(nextOpen);
      }
      onOpenChange?.(nextOpen);
    },
    [isControlled, onOpenChange]
  );

  const handleOpenAutoFocus = useCallback((event: Event) => {
    const targetItem = findInitialFocusMenuItem(contentRef.current);
    if (targetItem) {
      event.preventDefault();
      targetItem.focus({ preventScroll: true });
    }
  }, []);

  const handleCloseAutoFocus = useCallback(
    (event: Event) => {
      onCloseAutoFocus?.(event);
      if (event.defaultPrevented) {
        tabDirectionRef.current = null;
        return;
      }
      const direction = tabDirectionRef.current;
      tabDirectionRef.current = null;
      if (direction !== null) {
        const target = findAdjacentTabbable(triggerRef.current, direction, contentRef.current);
        if (target) {
          target.focus();
          if (document.activeElement === target) {
            event.preventDefault();
          }
        }
      }
    },
    [onCloseAutoFocus]
  );

  const handleKeyDown = useCallback(
    (event: React.KeyboardEvent<HTMLDivElement>) => {
      if (event.key === 'Tab' && !event.altKey && !event.ctrlKey && !event.metaKey) {
        tabDirectionRef.current = event.shiftKey ? -1 : 1;
        handleOpenChange(false);
      }
    },
    [handleOpenChange]
  );

  return {
    resolvedOpen,
    triggerRef,
    contentRef,
    handleOpenChange,
    handleOpenAutoFocus,
    handleCloseAutoFocus,
    handleKeyDown,
  };
}
