import type { FmEntry, FmStorageMedium } from '../../../types/filemanager';
import type { PaneLocation, SortKey } from '../fileManagerTypes';

export const FILE_NAME_COLLATOR = new Intl.Collator('zh-Hans-CN', {
  numeric: true,
  sensitivity: 'base',
});

export function compareFmEntries(
  a: FmEntry,
  b: FmEntry,
  sortKey: SortKey,
  sortAsc: boolean
): number {
  if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
  let cmp = 0;
  if (sortKey === 'name') {
    cmp = FILE_NAME_COLLATOR.compare(a.name, b.name);
  } else if (sortKey === 'size') {
    cmp = a.size - b.size;
  } else {
    cmp = a.modified_time - b.modified_time;
  }
  return sortAsc ? cmp : -cmp;
}

export interface FilterAndSortFmEntriesOptions {
  kindFilter: string;
  localQuery: string;
  sortKey: SortKey;
  sortAsc: boolean;
}

export function filterAndSortFmEntries(
  entries: FmEntry[],
  { kindFilter, localQuery, sortKey, sortAsc }: FilterAndSortFmEntriesOptions
): FmEntry[] {
  const filtered = entries.filter((it) => {
    if (kindFilter !== 'all' && it.media_kind !== kindFilter) return false;
    if (
      localQuery &&
      !it.name.toLowerCase().includes(localQuery) &&
      !it.path.toLowerCase().includes(localQuery)
    ) {
      return false;
    }
    return true;
  });
  return [...filtered].sort((a, b) => compareFmEntries(a, b, sortKey, sortAsc));
}

export interface FmEntryCounts {
  total: number;
  folders: number;
  files: number;
}

export function countFmEntries(entries: FmEntry[]): FmEntryCounts {
  let folders = 0;
  let files = 0;
  for (const entry of entries) {
    if (entry.is_dir) folders += 1;
    else files += 1;
  }
  return {
    total: entries.length,
    folders,
    files,
  };
}

export interface GroupedFmMedia {
  localMedia: FmStorageMedium[];
  mountMedia: FmStorageMedium[];
  gdriveMedia: FmStorageMedium[];
}

export function groupMediaByKind(media: FmStorageMedium[]): GroupedFmMedia {
  return {
    localMedia: media.filter((m) => m.group === 'local'),
    mountMedia: media.filter((m) => m.group === 'mount'),
    gdriveMedia: media.filter((m) => m.group === 'gdrive'),
  };
}

export function canTransferToPeerLocation(
  peerLocation: PaneLocation | null,
  activeMedium: FmStorageMedium | null,
  currentPath: string | undefined,
  selectedCount: number
): boolean {
  return Boolean(
    peerLocation &&
    !peerLocation.readOnly &&
    selectedCount > 0 &&
    !(
      peerLocation.medium === activeMedium?.medium &&
      peerLocation.driveId === activeMedium?.drive_id &&
      peerLocation.path === currentPath
    )
  );
}

export function getSuggestedLocalOutputDir(peerLocation: PaneLocation | null): string | undefined {
  return peerLocation && peerLocation.medium === 'local' ? peerLocation.path : undefined;
}
