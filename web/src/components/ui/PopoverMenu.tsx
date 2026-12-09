import React, { useCallback, useEffect, useRef } from 'react';
import { createPortal } from 'react-dom';

function getPopoverMenuItems(menuEl: HTMLElement | null): HTMLElement[] {
  if (!menuEl) return [];
  const roleItems = Array.from(
    menuEl.querySelectorAll<HTMLElement>(
      '[role="menuitem"]:not(:disabled):not([aria-disabled="true"])'
    )
  );
  if (roleItems.length > 0) return roleItems;
  return Array.from(
    menuEl.querySelectorAll<HTMLElement>(
      'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])'
    )
  );
}

export function PopoverMenu({
  open,
  onClose,
  top,
  left,
  triggerRef,
  triggerEl,
  ariaLabel,
  className = '',
  children,
}: {
  open: boolean;
  onClose: () => void;
  top: number;
  left: number;
  triggerRef?: React.RefObject<HTMLElement | null>;
  triggerEl?: HTMLElement | null;
  ariaLabel?: string;
  className?: string;
  children: React.ReactNode;
}) {
  const menuRef = useRef<HTMLDivElement | null>(null);
  const onCloseRef = useRef(onClose);
  onCloseRef.current = onClose;
  const triggerRefLatest = useRef(triggerRef);
  triggerRefLatest.current = triggerRef;
  const triggerElLatest = useRef(triggerEl);
  triggerElLatest.current = triggerEl;

  const closeAndRestoreFocus = useCallback(() => {
    const target = triggerRefLatest.current?.current ?? triggerElLatest.current ?? null;
    onCloseRef.current();
    if (target && target.isConnected) {
      target.focus();
    }
  }, []);

  // Move focus into the menu only when transitioning to open so parent re-renders
  // (e.g. polling with fresh inline onClose callbacks) never yank focus back to item 1.
  useEffect(() => {
    if (!open) return;
    const menuEl = menuRef.current;
    if (!menuEl) return;
    const items = getPopoverMenuItems(menuEl);
    (items[0] ?? menuEl).focus();
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const menuEl = menuRef.current;
      if (e.key === 'Escape' || e.key === 'Tab') {
        e.preventDefault();
        e.stopPropagation();
        closeAndRestoreFocus();
        return;
      }

      if (!menuEl) return;
      const items = getPopoverMenuItems(menuEl);
      if (items.length === 0) return;

      const activeIdx = items.indexOf(document.activeElement as HTMLElement);
      if (e.key === 'ArrowDown') {
        e.preventDefault();
        e.stopPropagation();
        const nextIdx = activeIdx < 0 ? 0 : (activeIdx + 1) % items.length;
        items[nextIdx].focus();
      } else if (e.key === 'ArrowUp') {
        e.preventDefault();
        e.stopPropagation();
        const prevIdx =
          activeIdx < 0 ? items.length - 1 : (activeIdx - 1 + items.length) % items.length;
        items[prevIdx].focus();
      } else if (e.key === 'Home') {
        e.preventDefault();
        e.stopPropagation();
        items[0].focus();
      } else if (e.key === 'End') {
        e.preventDefault();
        e.stopPropagation();
        items[items.length - 1].focus();
      }
    };
    window.addEventListener('keydown', onKeyDown, true);
    return () => window.removeEventListener('keydown', onKeyDown, true);
  }, [open, closeAndRestoreFocus]);

  if (!open) return null;

  return createPortal(
    <>
      <div
        aria-hidden="true"
        className="fixed inset-0 z-[75]"
        onClick={closeAndRestoreFocus}
        onContextMenu={(e) => {
          e.preventDefault();
          closeAndRestoreFocus();
        }}
      />
      <div
        ref={menuRef}
        role="menu"
        aria-label={ariaLabel}
        tabIndex={-1}
        style={{ top, left }}
        className={`fixed z-[80] focus:outline-none ${className}`}
      >
        {children}
      </div>
    </>,
    document.body
  );
}
