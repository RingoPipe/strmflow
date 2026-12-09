import React, { useEffect, useState } from 'react';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types';
import { resolveDropAction } from '../fileManagerTypes';
import type { FmDragPayload } from '../fileManagerTypes';

export interface UseDragDropControllerParams {
  paneId: string;
  onActivatePane: () => void;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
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
    src: { medium: string; drive_id: string; item_ids: string[] },
    dst: { medium: string; drive_id: string; path: string; folder_id: string }
  ) => Promise<void>;
}

export function useDragDropController({
  paneId,
  onActivatePane,
  notify,
  activeMedium,
  listing,
  readOnly,
  busyAction,
  selectedIds,
  setSelectedIds,
  anchorIdxRef,
  selectedItems,
  dragPayload,
  onDragPayloadChange,
  executeTransfer,
}: UseDragDropControllerParams) {
  const [dropHighlight, setDropHighlight] = useState<{
    targetKey: string;
    label: string;
    action: 'copy' | 'move';
    sameStore: boolean;
    forbidden?: boolean;
  } | null>(null);


  useEffect(() => {
    if (!dragPayload) {
      setDropHighlight(null);
    }
  }, [dragPayload]);

  // Drag-and-drop handlers
  const handleRowDragStart = (e: React.DragEvent, idx: number, entry: FmEntry) => {
    if (!activeMedium || !listing || busyAction) {
      e.preventDefault();
      return;
    }
    onActivatePane();
    let dragItems: FmEntry[];
    if (selectedIds.has(entry.id)) {
      dragItems = selectedItems;
    } else {
      setSelectedIds(new Set([entry.id]));
      anchorIdxRef.current = idx;
      dragItems = [entry];
    }
    const payload: FmDragPayload = {
      srcPaneId: paneId,
      srcMedium: activeMedium.medium,
      srcDriveId: activeMedium.drive_id,
      srcPath: listing.current_path,
      srcReadOnly: readOnly,
      items: dragItems.map((it) => ({
        id: it.id,
        name: it.name,
        path: it.path,
        is_dir: it.is_dir,
      })),
    };
    onDragPayloadChange(payload);
    e.dataTransfer.effectAllowed = readOnly ? 'copy' : 'copyMove';
    e.dataTransfer.setData('text/plain', dragItems.map((i) => i.name).join(', '));
  };

  const handleRowDragEnd = () => {
    onDragPayloadChange(null);
    setDropHighlight(null);
  };

  const canDropOntoTarget = (
    targetPath: string,
    targetFolderId: string
  ): { allowed: boolean; reason?: string } => {
    if (!dragPayload || !activeMedium) return { allowed: false };
    if (readOnly) return { allowed: false, reason: '目标网盘为只读，无法投放' };
    const sameStore =
      dragPayload.srcMedium === activeMedium.medium &&
      dragPayload.srcDriveId === activeMedium.drive_id;
    if (sameStore) {
      if (targetPath === dragPayload.srcPath) {
        return { allowed: false };
      }
      // Cannot drop a folder into itself or inside one of the dragged folders
      for (const it of dragPayload.items) {
        if (it.id === targetFolderId || it.path === targetPath) {
          return { allowed: false };
        }
        if (it.is_dir && targetPath.startsWith(`${it.path.replace(/\/$/, '')}/`)) {
          return { allowed: false };
        }
      }
    }
    return { allowed: true };
  };

  const handleDragOverTarget = (
    e: React.DragEvent,
    targetKey: string,
    targetPath: string,
    targetFolderId: string
  ) => {
    if (!dragPayload || !activeMedium) return;
    const check = canDropOntoTarget(targetPath, targetFolderId);
    if (!check.allowed) {
      if (check.reason) {
        e.preventDefault();
        e.dataTransfer.dropEffect = 'none';
        setDropHighlight({
          targetKey,
          label: check.reason,
          action: 'copy',
          sameStore: false,
          forbidden: true,
        });
      }
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    const { action, sameStore } = resolveDropAction(
      dragPayload,
      activeMedium.medium,
      activeMedium.drive_id,
      e
    );
    e.dataTransfer.dropEffect = action;
    const hint = sameStore
      ? action === 'move'
        ? '按住 Ctrl 改为复制'
        : '松手将复制'
      : action === 'copy'
        ? '按住 Shift 改为移动'
        : '松手将移动';
    setDropHighlight({
      targetKey,
      label: `${action === 'move' ? '移动' : '复制'} ${dragPayload.items.length} 项到 ${targetPath}（${hint}）`,
      action,
      sameStore,
    });
  };

  const handleDropOnTarget = (
    e: React.DragEvent,
    targetPath: string,
    targetFolderId: string
  ) => {
    e.preventDefault();
    e.stopPropagation();
    const currentDrag = dragPayload;
    onDragPayloadChange(null);
    setDropHighlight(null);
    if (!currentDrag || !activeMedium) return;
    const check = canDropOntoTarget(targetPath, targetFolderId);
    if (!check.allowed) {
      if (check.reason) notify('error', check.reason);
      return;
    }
    const { action } = resolveDropAction(
      currentDrag,
      activeMedium.medium,
      activeMedium.drive_id,
      e
    );
    void executeTransfer(
      action,
      {
        medium: currentDrag.srcMedium,
        drive_id: currentDrag.srcDriveId,
        item_ids: currentDrag.items.map((i) => i.id),
      },
      {
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        path: targetPath,
        folder_id: targetFolderId,
      }
    );
  };

  return {
    dropHighlight,
    setDropHighlight,
    handleRowDragStart,
    handleRowDragEnd,
    canDropOntoTarget,
    handleDragOverTarget,
    handleDropOnTarget,
  };
}
