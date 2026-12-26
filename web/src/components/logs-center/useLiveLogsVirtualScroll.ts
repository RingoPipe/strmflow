import { useCallback, useEffect, useRef } from 'react';
import { useVirtualizer } from '@tanstack/react-virtual';
import type { DisplayLogEvent } from '../../stores/sseLogStore';
import {
  DEFAULT_VIRTUAL_INITIAL_RECT,
  measureVirtualElement,
  observeVirtualElementRect,
} from '../../utils/virtualizer';

interface UseLiveLogsVirtualScrollOptions {
  filteredLogs: DisplayLogEvent[];
  newestFirst: boolean;
  autoScrollLock: boolean;
  paused: boolean;
  onUnlockAutoScroll: () => void;
}

export function useLiveLogsVirtualScroll({
  filteredLogs,
  newestFirst,
  autoScrollLock,
  paused,
  onUnlockAutoScroll,
}: UseLiveLogsVirtualScrollOptions) {
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const programmaticScrollRef = useRef(false);
  const programmaticScrollRafRef = useRef<number | null>(null);

  const cancelPendingScrollRaf = useCallback(() => {
    if (programmaticScrollRafRef.current !== null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(programmaticScrollRafRef.current);
      programmaticScrollRafRef.current = null;
    }
    programmaticScrollRef.current = false;
  }, []);

  useEffect(() => {
    return () => {
      cancelPendingScrollRaf();
    };
  }, [cancelPendingScrollRaf]);

  useEffect(() => {
    if (newestFirst || !autoScrollLock || paused) {
      cancelPendingScrollRaf();
    }
  }, [newestFirst, autoScrollLock, paused, cancelPendingScrollRaf]);

  const rowVirtualizer = useVirtualizer({
    count: filteredLogs.length,
    getScrollElement: () => scrollContainerRef.current,
    estimateSize: () => 44,
    overscan: 12,
    initialRect: DEFAULT_VIRTUAL_INITIAL_RECT,
    observeElementRect: observeVirtualElementRect,
    measureElement: measureVirtualElement,
    getItemKey: (index) => {
      const item = filteredLogs[index];
      return item ? `${item.id}:${item.timestamp}:${item.scope}` : index;
    },
  });

  const scrollToBottom = useCallback(() => {
    const el = scrollContainerRef.current;
    if (!el) return;
    programmaticScrollRef.current = true;
    if (programmaticScrollRafRef.current !== null && typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(programmaticScrollRafRef.current);
      programmaticScrollRafRef.current = null;
    }
    if (filteredLogs.length > 0) {
      rowVirtualizer.scrollToIndex(filteredLogs.length - 1, { align: 'end' });
    }
    el.scrollTop = el.scrollHeight;
    if (typeof requestAnimationFrame === 'function') {
      programmaticScrollRafRef.current = requestAnimationFrame(() => {
        programmaticScrollRafRef.current = null;
        const currentEl = scrollContainerRef.current;
        if (currentEl) {
          currentEl.scrollTop = currentEl.scrollHeight;
        }
        programmaticScrollRef.current = false;
      });
    } else {
      programmaticScrollRef.current = false;
    }
  }, [filteredLogs.length, rowVirtualizer]);

  useEffect(() => {
    if (!newestFirst && autoScrollLock && !paused && filteredLogs.length > 0) {
      scrollToBottom();
    }
  }, [newestFirst, autoScrollLock, paused, filteredLogs, scrollToBottom]);

  const handleScroll = useCallback(() => {
    if (newestFirst || !autoScrollLock || programmaticScrollRef.current) return;
    const el = scrollContainerRef.current;
    if (!el) return;
    const distanceFromBottom = el.scrollHeight - el.scrollTop - el.clientHeight;
    if (distanceFromBottom > 32) {
      onUnlockAutoScroll();
    }
  }, [newestFirst, autoScrollLock, onUnlockAutoScroll]);

  return {
    scrollContainerRef,
    rowVirtualizer,
    scrollToBottom,
    handleScroll,
  };
}
