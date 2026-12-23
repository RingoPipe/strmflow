import type { FmEntry } from '../../../types/filemanager';
import type { PaneLocation } from '../fileManagerTypes';

export interface PeerTransferTarget {
  medium: PaneLocation['medium'];
  drive_id: string;
  path: string;
  folder_id: string;
}

export function canDirectDownloadEntries(selectedItems: readonly FmEntry[]): boolean {
  return (
    selectedItems.length > 0 && selectedItems.length <= 5 && selectedItems.every((i) => !i.is_dir)
  );
}

export function getSelectionDockLabel(paneLabel?: string): string {
  return paneLabel ? `${paneLabel}已选文件批量操作` : '已选文件批量操作';
}

export function buildPeerTransferTarget(peerLocation: PaneLocation): PeerTransferTarget {
  return {
    medium: peerLocation.medium,
    drive_id: peerLocation.driveId,
    path: peerLocation.path,
    folder_id: peerLocation.folderId,
  };
}
