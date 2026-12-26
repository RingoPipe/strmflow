import type { ModuleTabKey } from '../../types/common';
import {
  armSuppressNextPop,
  clearLastHandledPop,
  clearSuppressNextPop,
  getCommittedHistoryIdx,
  getLastHandledPop,
  isSuppressNextPopArmed,
  readHistoryIdx,
  readHistoryTab,
  setCommittedHistoryIdx,
  setLastHandledPop,
  stampInitialHistoryState,
} from './historyState';
import {
  type RouterHistoryState,
  getHashForTab,
  getPathForTab,
  parseTabFromLocation,
  shouldUseHashRouting,
} from './routes';

export function getInitialTab(): ModuleTabKey {
  if (typeof window === 'undefined') return 'dashboard';
  clearSuppressNextPop();
  clearLastHandledPop();
  const initialTab = parseTabFromLocation(window.location);
  stampInitialHistoryState(initialTab);
  return initialTab;
}

export function navigateToTab(tab: ModuleTabKey, options?: { replace?: boolean }): void {
  if (typeof window === 'undefined') return;
  clearSuppressNextPop();
  clearLastHandledPop();
  const replace = Boolean(options?.replace);
  const useHash = shouldUseHashRouting(window.location);
  const existingIdx = readHistoryIdx(window.history.state);
  const baseIdx = existingIdx ?? getCommittedHistoryIdx();
  const nextIdx = replace ? baseIdx : baseIdx + 1;
  const nextState: RouterHistoryState = { tab, historyIdx: nextIdx };

  if (useHash) {
    const targetHash = getHashForTab(tab);
    if (window.location.hash === targetHash) return;
    const nextUrl = `${window.location.pathname}${window.location.search}${targetHash}`;
    try {
      if (replace) {
        window.history.replaceState(nextState, '', nextUrl);
      } else {
        window.history.pushState(nextState, '', nextUrl);
      }
      setCommittedHistoryIdx(nextIdx);
    } catch {
      try {
        window.location.hash = targetHash;
      } catch {
        // Ignore location.hash failures in restricted environments
      }
    }
    return;
  }

  const targetPath = getPathForTab(tab);
  const currentNorm = window.location.pathname.replace(/\/+$/, '') || '/';
  if (currentNorm === targetPath && !window.location.hash) return;

  try {
    if (replace) {
      window.history.replaceState(nextState, '', targetPath);
    } else {
      window.history.pushState(nextState, '', targetPath);
    }
    setCommittedHistoryIdx(nextIdx);
  } catch {
    try {
      window.location.hash = getHashForTab(tab);
    } catch {
      // Ignore location.hash failures in restricted environments
    }
  }
}

export function commitHistoryNavigation(expectedTab?: ModuleTabKey): void {
  if (typeof window === 'undefined') return;
  clearSuppressNextPop();
  if (expectedTab && parseTabFromLocation(window.location) !== expectedTab) {
    navigateToTab(expectedTab);
    return;
  }
  const stateIdx = readHistoryIdx(window.history.state);
  if (stateIdx !== null) {
    setCommittedHistoryIdx(stateIdx);
  }
}

export function rollbackHistoryNavigation(
  fallbackTab: ModuleTabKey,
  options?: { targetHistoryIdx?: number | null; preserveCommittedIdx?: boolean }
): void {
  if (typeof window === 'undefined') return;
  const currentStateIdx = readHistoryIdx(window.history.state);
  const targetIdx =
    options && 'targetHistoryIdx' in options ? options.targetHistoryIdx : getCommittedHistoryIdx();
  if (currentStateIdx !== null && typeof targetIdx === 'number' && Number.isFinite(targetIdx)) {
    const delta = targetIdx - currentStateIdx;
    if (delta === 0) {
      clearSuppressNextPop();
      return;
    }
    armSuppressNextPop();
    try {
      window.history.go(delta);
      return;
    } catch {
      clearSuppressNextPop();
    }
  }
  if (options?.preserveCommittedIdx) {
    return;
  }
  navigateToTab(fallbackTab, { replace: true });
}

export function subscribeToNavigation(onTabChange: (tab: ModuleTabKey) => void): () => void {
  if (typeof window === 'undefined') return () => {};
  const handlePopState = () => {
    const stateIdx = readHistoryIdx(window.history.state);
    setLastHandledPop({ href: window.location.href, stateIdx });
    if (isSuppressNextPopArmed()) {
      clearSuppressNextPop();
      return;
    }
    onTabChange(parseTabFromLocation(window.location));
  };
  const handleHashChange = () => {
    const stateIdx = readHistoryIdx(window.history.state);
    const lastPop = getLastHandledPop();
    if (
      lastPop !== null &&
      lastPop.href === window.location.href &&
      lastPop.stateIdx === stateIdx
    ) {
      clearLastHandledPop();
      return;
    }
    clearLastHandledPop();
    if (isSuppressNextPopArmed()) {
      return;
    }
    const nextTab = parseTabFromLocation(window.location);
    if (
      stateIdx !== null &&
      stateIdx === getCommittedHistoryIdx() &&
      readHistoryTab(window.history.state) === nextTab
    ) {
      return;
    }
    onTabChange(nextTab);
  };
  window.addEventListener('popstate', handlePopState);
  window.addEventListener('hashchange', handleHashChange);
  return () => {
    clearSuppressNextPop();
    clearLastHandledPop();
    window.removeEventListener('popstate', handlePopState);
    window.removeEventListener('hashchange', handleHashChange);
  };
}
