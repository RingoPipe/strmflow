import type { FmEntry, FmStorageMedium } from '../../../../types/filemanager';
import type { FmDragPayload } from '../../fileManagerTypes';
import type {
  DropHighlightState,
  DropTargetCheckResult,
  TransferDestinationParticipant,
  TransferSourceParticipant,
} from './types';

export const READ_ONLY_DROP_REASON = '目标网盘为只读，无法投放';

export function buildDragPayload(
  paneId: string,
  activeMedium: FmStorageMedium,
  currentPath: string,
  readOnly: boolean,
  dragItems: FmEntry[]
): FmDragPayload {
  return {
    srcPaneId: paneId,
    srcMedium: activeMedium.medium,
    srcDriveId: activeMedium.drive_id,
    srcPath: currentPath,
    srcReadOnly: readOnly,
    items: dragItems.map((it) => ({
      id: it.id,
      name: it.name,
      path: it.path,
      is_dir: it.is_dir,
    })),
  };
}

export function evaluateDropTarget(
  currentDrag: FmDragPayload | null,
  activeMedium: FmStorageMedium | null,
  readOnly: boolean,
  targetPath: string,
  targetFolderId: string
): DropTargetCheckResult {
  if (!currentDrag || !activeMedium) return { allowed: false };
  if (readOnly) return { allowed: false, reason: READ_ONLY_DROP_REASON };
  const sameStore =
    currentDrag.srcMedium === activeMedium.medium &&
    currentDrag.srcDriveId === activeMedium.drive_id;
  if (sameStore) {
    if (targetPath === currentDrag.srcPath) {
      return { allowed: false };
    }
    // Cannot drop a folder into itself or inside one of the dragged folders
    for (const it of currentDrag.items) {
      if (it.id === targetFolderId || it.path === targetPath) {
        return { allowed: false };
      }
      if (it.is_dir && targetPath.startsWith(`${it.path.replace(/\/$/, '')}/`)) {
        return { allowed: false };
      }
    }
  }
  return { allowed: true };
}

export function buildForbiddenDropHighlight(targetKey: string, reason: string): DropHighlightState {
  return {
    targetKey,
    label: reason,
    action: 'copy',
    sameStore: false,
    forbidden: true,
  };
}

export function buildAllowedDropHighlight(
  targetKey: string,
  targetPath: string,
  itemCount: number,
  action: 'copy' | 'move',
  sameStore: boolean
): DropHighlightState {
  const hint = sameStore
    ? action === 'move'
      ? '按住 Ctrl 改为复制'
      : '松手将复制'
    : action === 'copy'
      ? '按住 Shift 改为移动'
      : '松手将移动';
  return {
    targetKey,
    label: `${action === 'move' ? '移动' : '复制'} ${itemCount} 项到 ${targetPath}（${hint}）`,
    action,
    sameStore,
  };
}

export function buildTransferParticipants(
  currentDrag: FmDragPayload,
  activeMedium: FmStorageMedium,
  targetPath: string,
  targetFolderId: string
): { src: TransferSourceParticipant; dst: TransferDestinationParticipant } {
  return {
    src: {
      medium: currentDrag.srcMedium,
      drive_id: currentDrag.srcDriveId,
      item_ids: currentDrag.items.map((i) => i.id),
    },
    dst: {
      medium: activeMedium.medium,
      drive_id: activeMedium.drive_id,
      path: targetPath,
      folder_id: targetFolderId,
    },
  };
}
