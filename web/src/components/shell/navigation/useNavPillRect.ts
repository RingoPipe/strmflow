import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { ModuleTabKey } from '../../../types/common';
import type { NavGroup } from '../navConfig';

export interface NavPillRect {
  top: number;
  height: number;
  width: number;
  left: number;
}

export function useNavPillRect(activeTab: ModuleTabKey, navGroups: NavGroup[]) {
  const navRef = useRef<HTMLElement>(null);
  const itemRefs = useRef<Record<string, HTMLButtonElement | null>>({});
  const [pillRect, setPillRect] = useState<NavPillRect | null>(null);

  const measurePill = useCallback(() => {
    const navEl = navRef.current;
    const btnEl = itemRefs.current[activeTab];
    if (!navEl || !btnEl) {
      setPillRect(null);
      return;
    }
    const navRect = navEl.getBoundingClientRect();
    const btnRect = btnEl.getBoundingClientRect();
    if (btnRect.width === 0 || btnRect.height === 0) {
      setPillRect(null);
      return;
    }
    setPillRect({
      top: btnRect.top - navRect.top + navEl.scrollTop,
      left: btnRect.left - navRect.left + navEl.scrollLeft,
      width: btnRect.width,
      height: btnRect.height,
    });
  }, [activeTab]);

  useLayoutEffect(() => {
    measurePill();
  }, [measurePill, navGroups]);

  useEffect(() => {
    const navEl = navRef.current;
    if (!navEl) return;
    let ro: ResizeObserver | null = null;
    if (typeof ResizeObserver !== 'undefined') {
      ro = new ResizeObserver(() => measurePill());
      ro.observe(navEl);
    }
    let alive = true;
    const fonts = typeof document !== 'undefined' ? document.fonts : undefined;
    if (fonts?.ready) {
      void fonts.ready.then(() => {
        if (alive) measurePill();
      });
    }
    return () => {
      alive = false;
      ro?.disconnect();
    };
  }, [measurePill]);

  return { navRef, itemRefs, pillRect };
}
