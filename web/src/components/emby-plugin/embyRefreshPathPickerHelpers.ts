import type { FmEntry, FmListResp, FmStorageMedium } from '../../types/filemanager';
import { FILE_NAME_COLLATOR } from '../file-manager/hooks/filePaneEntries';

export interface FmListRequestParams {
  medium: FmStorageMedium['medium'];
  drive_id: string;
  path: string;
  folder_id: string;
}

export function selectPreferredMediumId(
  media: readonly FmStorageMedium[],
  currentSelectedId: string
): string {
  if (currentSelectedId && media.some((m) => m.id === currentSelectedId)) {
    return currentSelectedId;
  }
  const preferred = media.find((m) => m.medium === 'local') || media[0];
  return preferred?.id || '';
}

export function resolveActiveMedium(
  media: readonly FmStorageMedium[],
  selectedMediumId: string
): FmStorageMedium | undefined {
  return media.find((m) => m.id === selectedMediumId) || media[0];
}

export function buildFmListRequest(
  medium: Pick<FmStorageMedium, 'medium' | 'drive_id' | 'root_path'>,
  path?: string,
  folderId?: string
): FmListRequestParams {
  return {
    medium: medium.medium,
    drive_id: medium.drive_id,
    path: medium.medium === 'local' ? path || medium.root_path : '',
    folder_id: medium.medium === 'gdrive' ? folderId || '' : '',
  };
}

export function getSortedDirectories(listing: Pick<FmListResp, 'entries'> | null): FmEntry[] {
  return (listing?.entries || [])
    .filter((e) => e.is_dir)
    .sort((a, b) => FILE_NAME_COLLATOR.compare(a.name, b.name));
}

export function filterDirectoriesByQuery(dirs: readonly FmEntry[], searchQuery: string): FmEntry[] {
  const q = searchQuery.trim().toLowerCase();
  if (!q) return [...dirs];
  return dirs.filter((d) => d.name.toLowerCase().includes(q));
}

export function formatMediumOptionLabel(
  medium: Pick<FmStorageMedium, 'medium' | 'label' | 'subtitle'>
): string {
  const prefix = medium.medium === 'gdrive' ? '[网盘] ' : '[本地] ';
  return `${prefix}${medium.label} (${medium.subtitle})`;
}
