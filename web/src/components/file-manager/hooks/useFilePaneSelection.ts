import React, { useCallback, useEffect, useRef, useState } from 'react';
import type { FmEntry } from '../../../types/filemanager';
import type { ContextMenuState } from '../fileManagerTypes';

export function useFilePaneSelection({
  displayedEntries,
  displayedEntriesRef,
  onActivatePane,
}: {
  displayedEntries: FmEntry[];
  displayedEntriesRef: React.MutableRefObject<FmEntry[]>;
  onActivatePane: () => void;
}) {
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const selectedIdsRef = useRef<Set<string>>(selectedIds);
  selectedIdsRef.current = selectedIds;
  const anchorIdxRef = useRef<number | null>(null);

  const [ctxMenu, setCtxMenu] = useState<ContextMenuState | null>(null);
  const ctxMenuRef = useRef<HTMLDivElement | null>(null);
  const ctxMenuTriggerRef = useRef<HTMLElement | null>(null);
  const lastCtxMenuTriggerRef = useRef<HTMLElement | null>(null);

  const closeContextMenu = useCallback((restoreFocus = false) => {
    setCtxMenu(null);
    const trigger = ctxMenuTriggerRef.current;
    ctxMenuTriggerRef.current = null;
    if (restoreFocus && trigger && trigger.isConnected) {
      lastCtxMenuTriggerRef.current = null;
      trigger.focus();
    } else if (!restoreFocus && trigger) {
      lastCtxMenuTriggerRef.current = trigger;
    }
  }, []);

  // Dismiss context menu on scroll (Radix DropdownMenu handles focus, outside click, and Escape)
  useEffect(() => {
    if (!ctxMenu) return;
    const onScroll = () => closeContextMenu(false);
    window.addEventListener('scroll', onScroll, true);
    return () => {
      window.removeEventListener('scroll', onScroll, true);
    };
  }, [ctxMenu, closeContextMenu]);

  const toggleSelectAll = useCallback(() => {
    if (displayedEntries.length > 0 && displayedEntries.every((e) => selectedIds.has(e.id))) {
      setSelectedIds(new Set());
      anchorIdxRef.current = null;
    } else {
      setSelectedIds(new Set(displayedEntries.map((e) => e.id)));
      anchorIdxRef.current = displayedEntries.length > 0 ? 0 : null;
    }
  }, [displayedEntries, selectedIds]);

  // Windows Explorer style row selection (Click / Ctrl+Click / Shift+Click)
  const handleRowSelect = useCallback(
    (
      idx: number,
      entry: FmEntry,
      ev: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean },
      fromCheckbox = false
    ) => {
      onActivatePane();
      const isCtrl = ev.ctrlKey || ev.metaKey;
      const isShift = ev.shiftKey;
      const currentEntries = displayedEntriesRef.current;

      if (isShift && anchorIdxRef.current !== null && currentEntries.length > 0) {
        const clampedAnchor = Math.max(
          0,
          Math.min(anchorIdxRef.current, currentEntries.length - 1)
        );
        const clampedIdx = Math.max(0, Math.min(idx, currentEntries.length - 1));
        const start = Math.min(clampedAnchor, clampedIdx);
        const end = Math.max(clampedAnchor, clampedIdx);
        const rangeIds = currentEntries.slice(start, end + 1).map((e) => e.id);
        if (isCtrl || fromCheckbox) {
          setSelectedIds((prev) => {
            const next = new Set(prev);
            rangeIds.forEach((id) => next.add(id));
            return next;
          });
        } else {
          setSelectedIds(new Set(rangeIds));
        }
        return;
      }

      if (isCtrl || fromCheckbox) {
        setSelectedIds((prev) => {
          const next = new Set(prev);
          if (next.has(entry.id)) next.delete(entry.id);
          else next.add(entry.id);
          return next;
        });
        anchorIdxRef.current = idx;
        return;
      }

      // Plain left-click on row: select single item & update anchor
      setSelectedIds(new Set([entry.id]));
      anchorIdxRef.current = idx;
    },
    [displayedEntriesRef, onActivatePane]
  );

  const openRowContextMenu = useCallback(
    (e: React.MouseEvent, idx: number, entry: FmEntry) => {
      e.preventDefault();
      e.stopPropagation();
      onActivatePane();
      if (!selectedIdsRef.current.has(entry.id)) {
        setSelectedIds(new Set([entry.id]));
        anchorIdxRef.current = idx;
      }
      ctxMenuTriggerRef.current = e.currentTarget instanceof HTMLElement ? e.currentTarget : null;
      const estW = 216;
      const estH = 340;
      const x = Math.min(e.clientX, Math.max(8, window.innerWidth - estW - 8));
      const y = Math.min(e.clientY, Math.max(8, window.innerHeight - estH - 8));
      setCtxMenu({ x, y, kind: 'item', targetEntry: entry });
    },
    [onActivatePane]
  );

  const openBlankContextMenu = useCallback(
    (e: React.MouseEvent) => {
      e.preventDefault();
      onActivatePane();
      ctxMenuTriggerRef.current = e.currentTarget instanceof HTMLElement ? e.currentTarget : null;
      const estW = 200;
      const estH = 210;
      const x = Math.min(e.clientX, Math.max(8, window.innerWidth - estW - 8));
      const y = Math.min(e.clientY, Math.max(8, window.innerHeight - estH - 8));
      setCtxMenu({ x, y, kind: 'blank' });
    },
    [onActivatePane]
  );

  const openRowContextMenuFromElement = useCallback(
    (anchorEl: HTMLElement, idx: number, entry: FmEntry) => {
      onActivatePane();
      if (!selectedIdsRef.current.has(entry.id)) {
        setSelectedIds(new Set([entry.id]));
        anchorIdxRef.current = idx;
      }
      ctxMenuTriggerRef.current = anchorEl;
      const rect = anchorEl.getBoundingClientRect();
      const estW = 216;
      const estH = 340;
      const x = Math.max(8, Math.min(rect.right - estW, window.innerWidth - estW - 8));
      const y = Math.max(8, Math.min(rect.bottom + 4, window.innerHeight - estH - 8));
      setCtxMenu({ x, y, kind: 'item', targetEntry: entry });
    },
    [onActivatePane]
  );

  const openBlankContextMenuFromElement = useCallback(
    (anchorEl: HTMLElement) => {
      onActivatePane();
      ctxMenuTriggerRef.current = anchorEl;
      const rect = anchorEl.getBoundingClientRect();
      const estW = 200;
      const estH = 210;
      const x = Math.max(8, Math.min(rect.left + 16, window.innerWidth - estW - 8));
      const y = Math.max(8, Math.min(rect.top + 16, window.innerHeight - estH - 8));
      setCtxMenu({ x, y, kind: 'blank' });
    },
    [onActivatePane]
  );

  return {
    selectedIds,
    setSelectedIds,
    anchorIdxRef,
    ctxMenu,
    setCtxMenu,
    closeContextMenu,
    ctxMenuRef,
    lastCtxMenuTriggerRef,
    toggleSelectAll,
    handleRowSelect,
    openRowContextMenu,
    openBlankContextMenu,
    openRowContextMenuFromElement,
    openBlankContextMenuFromElement,
  };
}
