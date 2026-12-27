import { useCallback, useEffect, useRef, useState } from 'react';
import type React from 'react';
import type { DashboardWidgetSize, DashboardWidgetType } from '../../../types/dashboardLayout';
import { computePointerInsertIndex } from './layoutPacker';
import { getWidgetMeta } from './widgetRegistry';

export interface ActiveWidgetDrag {
  source: 'canvas' | 'warehouse';
  uid: string | null;
  type: DashboardWidgetType;
  size: DashboardWidgetSize;
  label: string;
  x: number;
  y: number;
  insertIndex: number;
  overWarehouse: boolean;
}

interface UseWidgetPointerDragOptions {
  enabled: boolean;
  canvasRef: React.RefObject<HTMLElement | null>;
  warehouseRef: React.RefObject<HTMLElement | null>;
  onInsert: (type: DashboardWidgetType, insertIndex: number) => void;
  onReorder: (uid: string, insertIndex: number) => void;
  onRemove: (uid: string) => void;
}

function isPointInsideElement(el: HTMLElement | null, x: number, y: number): boolean {
  if (!el) return false;
  const rect = el.getBoundingClientRect();
  return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
}

function measureCanvasInsertIndex(
  canvasEl: HTMLElement | null,
  excludeUid: string | null,
  x: number,
  y: number
): number {
  if (!canvasEl) return 0;
  const nodes = Array.from(canvasEl.querySelectorAll<HTMLElement>('[data-widget-uid]')).filter(
    (node) => node.dataset.widgetUid !== excludeUid
  );
  const rects = nodes.map((node) => {
    const r = node.getBoundingClientRect();
    return { top: r.top, bottom: r.bottom, left: r.left, width: r.width };
  });
  return computePointerInsertIndex(rects, x, y);
}

export function useWidgetPointerDrag({
  enabled,
  canvasRef,
  warehouseRef,
  onInsert,
  onReorder,
  onRemove,
}: UseWidgetPointerDragOptions) {
  const [dragState, setDragState] = useState<ActiveWidgetDrag | null>(null);
  const dragRef = useRef<ActiveWidgetDrag | null>(null);
  dragRef.current = dragState;

  const startCanvasDrag = useCallback(
    (
      event: React.PointerEvent<HTMLElement>,
      uid: string,
      type: DashboardWidgetType,
      size: DashboardWidgetSize
    ) => {
      if (!enabled || event.button !== 0) return;
      event.preventDefault();
      const insertIndex = measureCanvasInsertIndex(
        canvasRef.current,
        uid,
        event.clientX,
        event.clientY
      );
      setDragState({
        source: 'canvas',
        uid,
        type,
        size,
        label: getWidgetMeta(type).name,
        x: event.clientX,
        y: event.clientY,
        insertIndex,
        overWarehouse: false,
      });
    },
    [canvasRef, enabled]
  );

  const startWarehouseDrag = useCallback(
    (event: React.PointerEvent<HTMLElement>, type: DashboardWidgetType) => {
      if (!enabled || event.button !== 0) return;
      event.preventDefault();
      const meta = getWidgetMeta(type);
      const insertIndex = measureCanvasInsertIndex(
        canvasRef.current,
        null,
        event.clientX,
        event.clientY
      );
      setDragState({
        source: 'warehouse',
        uid: null,
        type,
        size: meta.defaultSize,
        label: meta.name,
        x: event.clientX,
        y: event.clientY,
        insertIndex,
        overWarehouse: true,
      });
    },
    [canvasRef, enabled]
  );

  const isDragging = dragState !== null;

  useEffect(() => {
    if (!isDragging) return;

    const handleMove = (event: PointerEvent) => {
      const current = dragRef.current;
      if (!current) return;
      const overWarehouse = isPointInsideElement(
        warehouseRef.current,
        event.clientX,
        event.clientY
      );
      const insertIndex = overWarehouse
        ? current.insertIndex
        : measureCanvasInsertIndex(canvasRef.current, current.uid, event.clientX, event.clientY);

      const next: ActiveWidgetDrag = {
        ...current,
        x: event.clientX,
        y: event.clientY,
        insertIndex,
        overWarehouse,
      };
      dragRef.current = next;
      setDragState(next);
    };

    const handleEnd = () => {
      const current = dragRef.current;
      setDragState(null);
      if (!current) return;

      if (current.source === 'canvas' && current.uid) {
        if (current.overWarehouse) {
          onRemove(current.uid);
        } else {
          onReorder(current.uid, current.insertIndex);
        }
      } else if (current.source === 'warehouse' && !current.overWarehouse) {
        onInsert(current.type, current.insertIndex);
      }
    };

    const handleCancel = () => {
      setDragState(null);
    };

    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        setDragState(null);
      }
    };

    window.addEventListener('pointermove', handleMove);
    window.addEventListener('pointerup', handleEnd);
    window.addEventListener('pointercancel', handleCancel);
    window.addEventListener('keydown', handleKeyDown);

    return () => {
      window.removeEventListener('pointermove', handleMove);
      window.removeEventListener('pointerup', handleEnd);
      window.removeEventListener('pointercancel', handleCancel);
      window.removeEventListener('keydown', handleKeyDown);
    };
  }, [isDragging, canvasRef, warehouseRef, onInsert, onRemove, onReorder]);

  return {
    dragState,
    startCanvasDrag,
    startWarehouseDrag,
  };
}
