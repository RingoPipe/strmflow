import type { FmListResp, FmStorageMedium } from '../../../../types/filemanager';
import type { PaneLocation } from '../../fileManagerTypes';
import type { LoadDirectoryOptions } from './types';

export function isMissingLocalRoot(medium: FmStorageMedium | null): boolean {
  return Boolean(medium && medium.medium === 'local' && medium.exists === false);
}

export function buildFmListRequest(
  medium: FmStorageMedium,
  opts: LoadDirectoryOptions | undefined,
  liveMode: boolean
) {
  const useLive = medium.medium === 'gdrive' ? Boolean(opts?.live ?? liveMode) : false;
  return {
    medium: medium.medium,
    drive_id: medium.drive_id,
    path: medium.medium === 'local' ? (opts?.path ?? medium.root_path) : '',
    folder_id: medium.medium === 'gdrive' ? (opts?.folderId ?? '') : '',
    live: useLive,
  };
}

export function buildPaneLocation(medium: FmStorageMedium, resp: FmListResp): PaneLocation {
  return {
    mediumId: medium.id,
    medium: medium.medium,
    driveId: medium.drive_id,
    path: resp.current_path,
    folderId: resp.current_id,
    readOnly: resp.read_only,
  };
}

export function buildFmSearchRequest({
  medium,
  currentPath,
  query,
  kindFilter,
}: {
  medium: FmStorageMedium;
  currentPath: string | undefined;
  query: string;
  kindFilter: string;
}) {
  return {
    medium: medium.medium,
    drive_id: medium.drive_id,
    root_path: currentPath || medium.root_path,
    q: query,
    kind: kindFilter,
    limit: 200,
  };
}
