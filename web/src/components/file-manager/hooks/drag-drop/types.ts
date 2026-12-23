import type React from 'react';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../../types/filemanager';
import type { FmDragPayload } from '../../fileManagerTypes';

export interface DropHighlightState {
  targetKey: string;
  label: string;
  action: 'copy' | 'move';
  sameStore: boolean;
  forbidden?: boolean;
}

export interface DropTargetCheckResult {
  allowed: boolean;
  reason?: string;
}

export interface TransferSourceParticipant {
  medium: string;
  drive_id: string;
  item_ids: string[];
}

export interface TransferDestinationParticipant {
  medium: string;
  drive_id: string;
  path: string;
  folder_id: string;
}

export interface UseDragDropControllerParams {
  paneId: string;
  onActivatePane: () => void;
  activeMedium: FmStorageMedium | null;
  listing: FmListResp | null;
  readOnly: boolean;
  busyAction: boolean;
  selectedIds: Set<string>;
  setSelectedIds: React.Dispatch<React.SetStateAction<Set<string>>>;
  anchorIdxRef: React.MutableRefObject<number | null>;
  selectedItems: FmEntry[];
  dragPayload: FmDragPayload | null;
  onDragPayloadChange: (p: FmDragPayload | null) => void;
  executeTransfer: (
    action: 'copy' | 'move',
    src: TransferSourceParticipant,
    dst: TransferDestinationParticipant
  ) => Promise<void>;
}
