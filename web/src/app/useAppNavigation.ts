import { type RefObject, useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';
import type { ModuleTabKey } from '../types/common';
import {
  commitHistoryNavigation,
  getCurrentHistoryIdx,
  getInitialTab,
  navigateToTab,
  rollbackHistoryNavigation,
  subscribeToNavigation,
} from '../utils/router';
import { useMediaQuery } from '../hooks/useMediaQuery';

interface UseAppNavigationOptions {
  confirmLeave: () => Promise<boolean>;
  mainRef: RefObject<HTMLElement>;
}

export function useAppNavigation({ confirmLeave, mainRef }: UseAppNavigationOptions) {
  const [activeTab, setActiveTab] = useState<ModuleTabKey>(() => getInitialTab());
  const [mobileNavOpen, setMobileNavOpen] = useState(false);

  const activeTabRef = useRef<ModuleTabKey>(activeTab);
  activeTabRef.current = activeTab;
  const mountedRef = useRef(true);
  const pendingNavigationRef = useRef(false);
  const pendingHistoryTargetRef = useRef<{ tab: ModuleTabKey; historyIdx: number | null } | null>(
    null
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const navigateTab = useCallback(
    async (nextTab: ModuleTabKey) => {
      if (nextTab === activeTabRef.current || pendingNavigationRef.current) return;
      pendingNavigationRef.current = true;
      try {
        const allowed = await confirmLeave();
        if (!allowed || !mountedRef.current) return;
        setActiveTab(nextTab);
        navigateToTab(nextTab);
      } finally {
        pendingNavigationRef.current = false;
      }
    },
    [confirmLeave]
  );

  useLayoutEffect(() => {
    if (mainRef.current) {
      mainRef.current.scrollTop = 0;
    }
  }, [activeTab, mainRef]);

  useEffect(() => {
    return subscribeToNavigation((nextTab) => {
      if (pendingNavigationRef.current) {
        const pendingTarget = pendingHistoryTargetRef.current;
        if (pendingTarget) {
          rollbackHistoryNavigation(pendingTarget.tab, {
            targetHistoryIdx: pendingTarget.historyIdx,
            preserveCommittedIdx: true,
          });
        } else {
          rollbackHistoryNavigation(activeTabRef.current);
        }
        return;
      }
      if (nextTab === activeTabRef.current) {
        commitHistoryNavigation();
        return;
      }
      pendingNavigationRef.current = true;
      pendingHistoryTargetRef.current = {
        tab: nextTab,
        historyIdx: getCurrentHistoryIdx(),
      };
      void (async () => {
        try {
          const allowed = await confirmLeave();
          if (!mountedRef.current) return;
          if (!allowed) {
            rollbackHistoryNavigation(activeTabRef.current);
            return;
          }
          commitHistoryNavigation(nextTab);
          setActiveTab(nextTab);
        } finally {
          pendingHistoryTargetRef.current = null;
          pendingNavigationRef.current = false;
        }
      })();
    });
  }, [confirmLeave]);

  const isDesktopLayout = useMediaQuery('(min-width: 1024px)');

  useEffect(() => {
    if (isDesktopLayout) {
      setMobileNavOpen(false);
    }
  }, [isDesktopLayout]);

  const handleOpenMobileNav = useCallback(() => {
    setMobileNavOpen(true);
  }, []);

  return {
    activeTab,
    navigateTab,
    mobileNavOpen,
    setMobileNavOpen,
    handleOpenMobileNav,
  };
}
