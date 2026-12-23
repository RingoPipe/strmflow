import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types/filemanager';
import type { PaneLocation } from '../fileManagerTypes';

export type TransferAction = 'copy' | 'move';

export interface PreviewModalData {
  item: FmEntry;
  medium: FmStorageMedium;
}

export interface BatchRenameModalData {
  medium: FmStorageMedium;
  items: FmEntry[];
}

export interface TransferModalData {
  action: TransferAction;
  medium: FmStorageMedium;
  itemCount: number;
  itemIds: string[];
}

export interface SyncCloudModalData {
  medium: FmStorageMedium;
  items: FmEntry[];
}

export interface CompareStrmModalData {
  medium: FmStorageMedium;
  listing: FmListResp;
}

export interface LocalOrganizeModalData {
  listing: FmListResp;
}

export function resolvePreviewModalData(
  previewTarget: FmEntry | null,
  activeMedium: FmStorageMedium | undefined
): PreviewModalData | null {
  return previewTarget && activeMedium ? { item: previewTarget, medium: activeMedium } : null;
}

export function resolveBatchRenameModalData(
  showBatchRename: boolean,
  activeMedium: FmStorageMedium | undefined,
  selectedItems: FmEntry[]
): BatchRenameModalData | null {
  return showBatchRename && activeMedium && selectedItems.length > 0
    ? { medium: activeMedium, items: selectedItems }
    : null;
}

export function resolveTransferModalData(
  transferAction: TransferAction | null,
  activeMedium: FmStorageMedium | undefined,
  selectedItems: FmEntry[]
): TransferModalData | null {
  return transferAction && activeMedium && selectedItems.length > 0
    ? {
        action: transferAction,
        medium: activeMedium,
        itemCount: selectedItems.length,
        itemIds: selectedItems.map((i) => i.id),
      }
    : null;
}

export function resolveTransferModalLabel(action: TransferAction): string {
  return action === 'move' ? '移动项目到目标位置' : '复制项目到目标位置';
}

export function resolveTransferInitialMediumId(
  peerLocation: PaneLocation | null,
  activeMedium: Pick<FmStorageMedium, 'id'>
): string {
  return peerLocation?.mediumId || activeMedium.id;
}

export function resolveSyncCloudModalData(
  showSyncModal: boolean,
  activeMedium: FmStorageMedium | undefined,
  isGdrive: boolean,
  selectedItems: FmEntry[]
): SyncCloudModalData | null {
  return showSyncModal && activeMedium && isGdrive && selectedItems.length > 0
    ? { medium: activeMedium, items: selectedItems }
    : null;
}

export function resolveCompareStrmModalData(
  showCompareStrm: boolean,
  activeMedium: FmStorageMedium | undefined,
  isGdrive: boolean,
  listing: FmListResp | null
): CompareStrmModalData | null {
  return showCompareStrm && activeMedium && isGdrive && listing
    ? { medium: activeMedium, listing }
    : null;
}

export function resolveLocalOrganizeModalData(
  showLocalOrganize: boolean,
  activeMedium: FmStorageMedium | undefined,
  isGdrive: boolean,
  listing: FmListResp | null
): LocalOrganizeModalData | null {
  return showLocalOrganize && activeMedium && !isGdrive && listing ? { listing } : null;
}
