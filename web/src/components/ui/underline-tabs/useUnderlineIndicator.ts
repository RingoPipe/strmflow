import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { IndicatorGeometry, UnderlineTabItem } from './types';

export function measureIndicatorGeometry(
  listEl: HTMLElement | null,
  activeEl: HTMLElement | undefined
): IndicatorGeometry | null {
  const width = activeEl?.offsetWidth ?? 0;
  if (!listEl || !activeEl || width <= 0) {
    return null;
  }
  return {
    left: activeEl.offsetLeft,
    width,
    ready: true,
  };
}

export function computeHorizontalScrollTarget(
  scrollLeft: number,
  clientWidth: number,
  scrollWidth: number,
  itemLeft: number,
  itemWidth: number
): number | null {
  if (scrollWidth <= clientWidth) return null;
  const itemRight = itemLeft + itemWidth;
  if (itemLeft < scrollLeft) {
    return itemLeft;
  }
  if (itemRight > scrollLeft + clientWidth) {
    return itemRight - clientWidth;
  }
  return null;
}

export function useUnderlineIndicator<T extends string>({
  active,
  tabs,
}: {
  active: T;
  tabs: UnderlineTabItem<T>[];
}) {
  const listRef = useRef<HTMLDivElement | null>(null);
  const triggerRefs = useRef<Map<string, HTMLButtonElement>>(new Map());
  const [indicator, setIndicator] = useState<IndicatorGeometry>({
    left: 0,
    width: 0,
    ready: false,
  });

  const setTriggerRef = useCallback((key: string, el: HTMLButtonElement | null) => {
    if (el) {
      triggerRefs.current.set(key, el);
    } else {
      triggerRefs.current.delete(key);
    }
  }, []);

  const measureIndicator = useCallback(() => {
    const next = measureIndicatorGeometry(listRef.current, triggerRefs.current.get(active));
    if (!next) {
      setIndicator((prev) => (prev.ready ? { left: 0, width: 0, ready: false } : prev));
      return;
    }
    setIndicator((prev) =>
      prev.ready && prev.left === next.left && prev.width === next.width ? prev : next
    );
  }, [active]);

  useLayoutEffect(() => {
    measureIndicator();
  }, [measureIndicator, tabs]);

  useEffect(() => {
    const listEl = listRef.current;
    if (!listEl || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => {
      measureIndicator();
    });
    observer.observe(listEl);
    const activeEl = triggerRefs.current.get(active);
    if (activeEl) {
      observer.observe(activeEl);
    }
    return () => observer.disconnect();
  }, [active, tabs, measureIndicator]);

  useEffect(() => {
    const listEl = listRef.current;
    const activeEl = triggerRefs.current.get(active);
    if (!listEl || !activeEl) return;
    const nextScrollLeft = computeHorizontalScrollTarget(
      listEl.scrollLeft,
      listEl.clientWidth,
      listEl.scrollWidth,
      activeEl.offsetLeft,
      activeEl.offsetWidth
    );
    if (nextScrollLeft !== null) {
      listEl.scrollLeft = nextScrollLeft;
    }
  }, [active, tabs]);

  return {
    listRef,
    setTriggerRef,
    indicator,
  };
}
