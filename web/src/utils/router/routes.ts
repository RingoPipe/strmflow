import type { ModuleTabKey } from '../../types/common';

export const MODULE_TABS: readonly ModuleTabKey[] = [
  'dashboard',
  'accounts',
  'drives',
  'files',
  'media-migrate',
  'tasks',
  'workflows',
  'records',
  'storage',
  'emby',
  'notify',
  'settings',
  'logs',
] as const;

export interface RouterHistoryState {
  tab: ModuleTabKey;
  historyIdx: number;
}

const TAB_SET = new Set<string>(MODULE_TABS);

function normalizeSegment(raw: string): string {
  const trimmed = (raw ?? '').trim().replace(/^#+/, '').replace(/^\/+/, '').replace(/\/+$/, '');
  if (!trimmed) return '';
  const first = trimmed.split(/[/?#]/)[0].toLowerCase();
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
  const clean = (pathname ?? '').replace(/\/+$/, '');
  if (clean === '' || clean === '/') return true;
  const seg = clean.replace(/^\/+/, '');
  if (seg.includes('/')) return false;
  return isModuleTabKey(seg.toLowerCase());
}

export function shouldUseHashRouting(
  loc: Pick<Location, 'protocol' | 'pathname' | 'hash'>
): boolean {
  if (loc.protocol === 'file:') return true;
  if ((loc.hash ?? '').startsWith('#/')) return true;
  return !isKnownPathname(loc.pathname ?? '');
}

export function parseTabFromLocation(loc: Pick<Location, 'pathname' | 'hash'>): ModuleTabKey {
  const hash = loc.hash ?? '';
  if (hash.startsWith('#/')) {
    const hashSeg = normalizeSegment(hash);
    if (!hashSeg) return 'dashboard';
    if (isModuleTabKey(hashSeg)) return hashSeg;
    return 'dashboard';
  }

  const pathSeg = normalizeSegment(loc.pathname ?? '');
  if (!pathSeg) return 'dashboard';
  if (isModuleTabKey(pathSeg)) return pathSeg;
  return 'dashboard';
}
