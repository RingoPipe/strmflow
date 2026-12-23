import React, { useCallback, useEffect, useRef, useState } from 'react';
import type { FmEntry } from '../../../types/filemanager';
import { notify } from '../../../stores/toastStore';
import { resolveDropAction } from '../fileManagerTypes';
import {
  buildAllowedDropHighlight,
  buildDragPayload,
  buildForbiddenDropHighlight,
  buildTransferParticipants,
  evaluateDropTarget,
} from './drag-drop/dragDropHelpers';
import type { DropHighlightState, UseDragDropControllerParams } from './drag-drop/types';

export type { DropHighlightState, UseDragDropControllerParams } from './drag-drop/types';

export function useDragDropController({
  paneId,
  onActivatePane,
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
  const [dropHighlight, setDropHighlight] = useState<DropHighlightState | null>(null);

  const selectedIdsRef = useRef(selectedIds);
  selectedIdsRef.current = selectedIds;
  const selectedItemsRef = useRef(selectedItems);
  selectedItemsRef.current = selectedItems;
  const dragPayloadRef = useRef(dragPayload);
  dragPayloadRef.current = dragPayload;

  useEffect(() => {
    if (!dragPayload) {
      setDropHighlight(null);
    }
  }, [dragPayload]);

  const clearDropHighlightForKey = useCallback((targetKey: string) => {
    setDropHighlight((cur) => (cur?.targetKey === targetKey ? null : cur));
  }, []);

  const handleRowDragStart = useCallback(
    (e: React.DragEvent, idx: number, entry: FmEntry) => {
      if (!activeMedium || !listing || busyAction) {
        e.preventDefault();
        return;
      }
      onActivatePane();
      let dragItems: FmEntry[];
      if (selectedIdsRef.current.has(entry.id)) {
        dragItems = selectedItemsRef.current;
      } else {
        setSelectedIds(new Set([entry.id]));
        anchorIdxRef.current = idx;
        dragItems = [entry];
      }
      const payload = buildDragPayload(
        paneId,
        activeMedium,
        listing.current_path,
        readOnly,
        dragItems
      );
      onDragPayloadChange(payload);
      e.dataTransfer.effectAllowed = readOnly ? 'copy' : 'copyMove';
      e.dataTransfer.setData('text/plain', dragItems.map((i) => i.name).join(', '));
    },
    [
      paneId,
      activeMedium,
      listing,
      readOnly,
      busyAction,
      onActivatePane,
      setSelectedIds,
      anchorIdxRef,
      onDragPayloadChange,
    ]
  );

  const handleRowDragEnd = useCallback(() => {
    onDragPayloadChange(null);
    setDropHighlight(null);
  }, [onDragPayloadChange]);

  const canDropOntoTarget = useCallback(
    (targetPath: string, targetFolderId: string) =>
      evaluateDropTarget(
        dragPayloadRef.current,
        activeMedium,
        readOnly,
        targetPath,
        targetFolderId
      ),
    [activeMedium, readOnly]
  );

  const handleDragOverTarget = useCallback(
    (e: React.DragEvent, targetKey: string, targetPath: string, targetFolderId: string) => {
      const currentDrag = dragPayloadRef.current;
      if (!currentDrag || !activeMedium) return;
      const check = canDropOntoTarget(targetPath, targetFolderId);
      if (!check.allowed) {
        if (check.reason) {
          e.preventDefault();
          e.dataTransfer.dropEffect = 'none';
          setDropHighlight(buildForbiddenDropHighlight(targetKey, check.reason));
        }
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      const { action, sameStore } = resolveDropAction(
        currentDrag,
        activeMedium.medium,
        activeMedium.drive_id,
        e
      );
      e.dataTransfer.dropEffect = action;
      setDropHighlight(
        buildAllowedDropHighlight(
          targetKey,
          targetPath,
          currentDrag.items.length,
          action,
          sameStore
        )
      );
    },
    [activeMedium, canDropOntoTarget]
  );

  const handleDropOnTarget = useCallback(
    (e: React.DragEvent, targetPath: string, targetFolderId: string) => {
      const currentDrag = dragPayloadRef.current;
      if (!currentDrag) return;
      e.preventDefault();
      e.stopPropagation();
      onDragPayloadChange(null);
      setDropHighlight(null);
      if (!activeMedium) return;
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
      const { src, dst } = buildTransferParticipants(
        currentDrag,
        activeMedium,
        targetPath,
        targetFolderId
      );
      void executeTransfer(action, src, dst);
    },
    [activeMedium, canDropOntoTarget, executeTransfer, onDragPayloadChange]
  );

  return {
    dropHighlight,
    setDropHighlight,
    clearDropHighlightForKey,
    handleRowDragStart,
    handleRowDragEnd,
    canDropOntoTarget,
    handleDragOverTarget,
    handleDropOnTarget,
  };
}
