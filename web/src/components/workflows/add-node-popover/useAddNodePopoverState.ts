import type React from 'react';
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';
import {
  buildGridRows,
  filterNodeCatalogGroups,
  resolveNextMenuFocusTarget,
  shouldAlignPopoverLeft,
} from './navigationHelpers';

export function useAddNodePopoverState() {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [alignLeft, setAlignLeft] = useState(false);

  const menuId = useId();
  const wrapperRef = useRef<HTMLDivElement | null>(null);
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const searchRef = useRef<HTMLInputElement | null>(null);
  const popoverRef = useRef<HTMLDivElement | null>(null);
  const focusFrameRef = useRef<number | null>(null);

  const cancelFocusFrame = useCallback(() => {
    if (focusFrameRef.current !== null) {
      cancelAnimationFrame(focusFrameRef.current);
      focusFrameRef.current = null;
    }
  }, []);

  const scheduleFocus = useCallback(
    (fn: () => void) => {
      cancelFocusFrame();
      focusFrameRef.current = requestAnimationFrame(() => {
        focusFrameRef.current = null;
        fn();
      });
    },
    [cancelFocusFrame]
  );

  useEffect(() => cancelFocusFrame, [cancelFocusFrame]);

  const closeAndReturnFocus = useCallback(
    (returnFocus = false) => {
      setOpen(false);
      setQuery('');
      if (returnFocus) {
        scheduleFocus(() => {
          triggerRef.current?.focus();
        });
      } else {
        cancelFocusFrame();
      }
    },
    [cancelFocusFrame, scheduleFocus]
  );

  const toggleOpen = useCallback(() => {
    setOpen((prev) => !prev);
  }, []);

  const filteredGroups = useMemo(() => filterNodeCatalogGroups(query), [query]);
  const gridRows = useMemo(() => buildGridRows(filteredGroups), [filteredGroups]);

  // Adjust horizontal alignment to keep popover within viewport bounds
  useEffect(() => {
    if (!open) return;
    const rect = triggerRef.current?.getBoundingClientRect();
    if (rect) {
      setAlignLeft(shouldAlignPopoverLeft(rect));
    }
    scheduleFocus(() => {
      searchRef.current?.focus();
    });
  }, [open, scheduleFocus]);

  // Outside click, Escape, and focus-outside (Tab) dismissal
  useEffect(() => {
    if (!open) return;
    const handlePointerDown = (e: PointerEvent) => {
      if (
        wrapperRef.current &&
        e.target instanceof Node &&
        !wrapperRef.current.contains(e.target)
      ) {
        closeAndReturnFocus(false);
      }
    };
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        e.stopPropagation();
        closeAndReturnFocus(true);
      }
    };
    const handleFocusIn = (e: FocusEvent) => {
      if (
        wrapperRef.current &&
        e.target instanceof Node &&
        !wrapperRef.current.contains(e.target)
      ) {
        closeAndReturnFocus(false);
      }
    };
    document.addEventListener('pointerdown', handlePointerDown);
    document.addEventListener('keydown', handleKeyDown);
    document.addEventListener('focusin', handleFocusIn);
    return () => {
      document.removeEventListener('pointerdown', handlePointerDown);
      document.removeEventListener('keydown', handleKeyDown);
      document.removeEventListener('focusin', handleFocusIn);
    };
  }, [open, closeAndReturnFocus]);

  const handleWrapperBlur = useCallback(
    (e: React.FocusEvent<HTMLDivElement>) => {
      if (!open) return;
      const nextFocused = e.relatedTarget instanceof Node ? e.relatedTarget : null;
      if (nextFocused && !wrapperRef.current?.contains(nextFocused)) {
        closeAndReturnFocus(false);
      }
    },
    [open, closeAndReturnFocus]
  );

  const handleMenuKeyDown = useCallback(
    (e: React.KeyboardEvent<HTMLDivElement>) => {
      const items = Array.from(
        popoverRef.current?.querySelectorAll<HTMLButtonElement>('[role="menuitem"]') || []
      );
      const activeEl = document.activeElement;
      const currentIdx = activeEl instanceof HTMLButtonElement ? items.indexOf(activeEl) : -1;
      const target = resolveNextMenuFocusTarget(e.key, {
        isSearchFocused: document.activeElement === searchRef.current,
        currentIdx,
        itemCount: items.length,
        gridRows,
      });

      if (target === null) return;
      e.preventDefault();
      if (target === 'search') {
        searchRef.current?.focus();
      } else {
        items[target]?.focus();
      }
    },
    [gridRows]
  );

  return {
    open,
    query,
    setQuery,
    alignLeft,
    menuId,
    wrapperRef,
    triggerRef,
    searchRef,
    popoverRef,
    filteredGroups,
    toggleOpen,
    closeAndReturnFocus,
    handleWrapperBlur,
    handleMenuKeyDown,
  };
}
