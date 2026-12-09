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

export function shouldUseHashRouting(loc: Pick<Location, 'protocol' | 'pathname' | 'hash'>): boolean {
  if (loc.protocol === 'file:') return true;
  if (loc.hash.startsWith('#/')) return true;
  return !isKnownPathname(loc.pathname);
}

export function parseTabFromLocation(
  loc: Pick<Location, 'pathname' | 'hash'>
): ModuleTabKey {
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

export function getInitialTab(): ModuleTabKey {
  if (typeof window === 'undefined') return 'dashboard';
  return parseTabFromLocation(window.location);
}

export function navigateToTab(
  tab: ModuleTabKey,
  options?: { replace?: boolean }
): void {
  if (typeof window === 'undefined') return;
  const replace = Boolean(options?.replace);
  const useHash = shouldUseHashRouting(window.location);

  if (useHash) {
    const targetHash = getHashForTab(tab);
    if (window.location.hash === targetHash) return;
    const nextUrl = `${window.location.pathname}${window.location.search}${targetHash}`;
    try {
      if (replace) {
        window.history.replaceState({ tab }, '', nextUrl);
      } else {
        window.history.pushState({ tab }, '', nextUrl);
      }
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
      window.history.replaceState({ tab }, '', targetPath);
    } else {
      window.history.pushState({ tab }, '', targetPath);
    }
  } catch {
    window.location.hash = getHashForTab(tab);
  }
}

export function subscribeToNavigation(onTabChange: (tab: ModuleTabKey) => void): () => void {
  if (typeof window === 'undefined') return () => {};
  const handleChange = () => {
    onTabChange(parseTabFromLocation(window.location));
  };
  window.addEventListener('popstate', handleChange);
  window.addEventListener('hashchange', handleChange);
  return () => {
    window.removeEventListener('popstate', handleChange);
    window.removeEventListener('hashchange', handleChange);
  };
}
