import type { ModuleTabKey } from '../types';

export const MODULE_TABS: readonly ModuleTabKey[] = [
  'dashboard',
  'accounts',
  'drives',
  'files',
  'tasks',
  'workflows',
  'records',
  'storage',
  'emby',
  'notify',
  'settings',
  'logs',
] as const;

const TAB_SET = new Set<string>(MODULE_TABS);

function normalizeSegment(raw: string): string {
  const trimmed = raw.trim().replace(/^#+/, '').replace(/^\/+/, '').replace(/\/+$/, '');
  if (!trimmed) return '';
  const first = trimmed.split('/')[0].toLowerCase();
  return first;
}

export function isModuleTabKey(value: string): value is ModuleTabKey {
  return TAB_SET.has(value);
}

export function getPathForTab(tab: ModuleTabKey): string {
  return tab === 'dashboard' ? '/' : `/${tab}`;
}

export function getHashForTab(tab: ModuleTabKey): string {
  return tab === 'dashboard' ? '#/' : `#/${tab}`;
}

function isKnownPathname(pathname: string): boolean {
  const clean = pathname.replace(/\/+$/, '');
  if (clean === '' || clean === '/') return true;
  const seg = clean.replace(/^\/+/, '');
  if (seg.includes('/')) return false;
  return isModuleTabKey(seg.toLowerCase());
}

export function shouldUseHashRouting(
  loc: Pick<Location, 'protocol' | 'pathname' | 'hash'>
): boolean {
  if (loc.protocol === 'file:') return true;
  if (loc.hash.startsWith('#/')) return true;
  return !isKnownPathname(loc.pathname);
}

export function parseTabFromLocation(loc: Pick<Location, 'pathname' | 'hash'>): ModuleTabKey {
  if (loc.hash.startsWith('#/')) {
    const hashSeg = normalizeSegment(loc.hash);
    if (!hashSeg) return 'dashboard';
    if (isModuleTabKey(hashSeg)) return hashSeg;
    return 'dashboard';
  }

  const pathSeg = normalizeSegment(loc.pathname);
  if (!pathSeg) return 'dashboard';
  if (isModuleTabKey(pathSeg)) return pathSeg;
  return 'dashboard';
}

interface RouterHistoryState {
  tab: ModuleTabKey;
  historyIdx: number;
}

let committedHistoryIdx = 0;
let suppressNextPop = false;

function readHistoryIdx(state: unknown): number | null {
  if (typeof state === 'object' && state !== null && 'historyIdx' in state) {
    const idx = (state as { historyIdx?: unknown }).historyIdx;
    if (typeof idx === 'number' && Number.isFinite(idx)) {
      return idx;
    }
  }
  return null;
}

function readHistoryTab(state: unknown): ModuleTabKey | null {
  if (typeof state === 'object' && state !== null && 'tab' in state) {
    const tab = (state as { tab?: unknown }).tab;
    if (typeof tab === 'string' && isModuleTabKey(tab)) {
      return tab;
    }
  }
  return null;
}

function stampInitialHistoryState(tab: ModuleTabKey): void {
  const existingIdx = readHistoryIdx(window.history.state);
  if (existingIdx !== null) {
    committedHistoryIdx = existingIdx;
    return;
  }
  committedHistoryIdx = 0;
  try {
    const baseState =
      typeof window.history.state === 'object' && window.history.state !== null
        ? (window.history.state as Record<string, unknown>)
        : {};
    window.history.replaceState({ ...baseState, tab, historyIdx: 0 }, '');
  } catch {
    // Ignore history.replaceState failures in restricted environments
  }
}

export function getInitialTab(): ModuleTabKey {
  if (typeof window === 'undefined') return 'dashboard';
  const initialTab = parseTabFromLocation(window.location);
  stampInitialHistoryState(initialTab);
  return initialTab;
}

export function navigateToTab(tab: ModuleTabKey, options?: { replace?: boolean }): void {
  if (typeof window === 'undefined') return;
  const replace = Boolean(options?.replace);
  const useHash = shouldUseHashRouting(window.location);
  const existingIdx = readHistoryIdx(window.history.state);
  const baseIdx = existingIdx ?? committedHistoryIdx;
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
      committedHistoryIdx = nextIdx;
    } catch {
      window.location.hash = targetHash;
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
    committedHistoryIdx = nextIdx;
  } catch {
    window.location.hash = getHashForTab(tab);
  }
}

export function commitHistoryNavigation(): void {
  if (typeof window === 'undefined') return;
  const stateIdx = readHistoryIdx(window.history.state);
  if (stateIdx !== null) {
    committedHistoryIdx = stateIdx;
  }
}

export function rollbackHistoryNavigation(fallbackTab: ModuleTabKey): void {
  if (typeof window === 'undefined') return;
  const currentStateIdx = readHistoryIdx(window.history.state);
  if (currentStateIdx !== null) {
    const delta = committedHistoryIdx - currentStateIdx;
    if (delta === 0) return;
    suppressNextPop = true;
    try {
      window.history.go(delta);
      return;
    } catch {
      suppressNextPop = false;
    }
  }
  navigateToTab(fallbackTab, { replace: true });
}

export function subscribeToNavigation(onTabChange: (tab: ModuleTabKey) => void): () => void {
  if (typeof window === 'undefined') return () => {};
  const handlePopState = () => {
    if (suppressNextPop) {
      suppressNextPop = false;
      const stateIdx = readHistoryIdx(window.history.state);
      if (stateIdx !== null) {
        committedHistoryIdx = stateIdx;
      }
      return;
    }
    onTabChange(parseTabFromLocation(window.location));
  };
  const handleHashChange = () => {
    const nextTab = parseTabFromLocation(window.location);
    if (suppressNextPop) {
      return;
    }
    const stateIdx = readHistoryIdx(window.history.state);
    if (
      stateIdx !== null &&
      stateIdx === committedHistoryIdx &&
      readHistoryTab(window.history.state) === nextTab
    ) {
      return;
    }
    onTabChange(nextTab);
  };
  window.addEventListener('popstate', handlePopState);
  window.addEventListener('hashchange', handleHashChange);
  return () => {
    window.removeEventListener('popstate', handlePopState);
    window.removeEventListener('hashchange', handleHashChange);
  };
}
