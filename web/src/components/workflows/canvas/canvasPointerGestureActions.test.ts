import { describe, expect, it, vi } from 'vitest';
import type { WorkflowNode } from '../../../types/workflows';
import type {
  ActiveDragState,
  ActivePanState,
  ActivePinchState,
  PendingViewportCommit,
  Point,
  WiringState,
} from './canvasViewportGeometry';
import {
  applyWiringUpdate,
  beginCanvasPan,
  beginNodeDrag,
  registerPointerDown,
} from './canvasPointerGestureActions';

const SAMPLE_NODE: WorkflowNode = {
  id: 'n1',
  kind: 'trigger_manual',
  label: 'Trigger',
  x: 120,
  y: 80,
  config: {},
  on_error: 'stop',
};

const SAMPLE_WIRING: WiringState = {
  sourceId: 'n1',
  sourcePort: 'out',
  startClientX: 200,
  startClientY: 160,
  startX: 300,
  startY: 120,
  curX: 300,
  curY: 120,
  hasDragged: false,
};

function makeContainerRect(): DOMRect {
  return {
    x: 10,
    y: 20,
    left: 10,
    top: 20,
    right: 810,
    bottom: 620,
    width: 800,
    height: 600,
    toJSON: () => ({}),
  };
}

describe('canvasPointerGestureActions', () => {
  it('updates wiring state and preserves gestureRectRef while a pinch gesture is active', () => {
    const rect = makeContainerRect();
    const containerEl = document.createElement('div');
    vi.spyOn(containerEl, 'getBoundingClientRect').mockReturnValue(rect);

    const refs = {
      containerRef: { current: containerEl as HTMLDivElement | null },
      pendingCommitRef: {
        current: { pan: false, zoom: false, drag: false, wiring: true } as PendingViewportCommit,
      },
      gestureRectRef: { current: null as DOMRect | null },
      pinchRef: { current: null as ActivePinchState | null },
      wiringRef: { current: null as WiringState | null },
    };
    const setWiring = vi.fn();

    applyWiringUpdate(SAMPLE_WIRING, refs, setWiring);
    expect(refs.pendingCommitRef.current.wiring).toBe(false);
    expect(refs.gestureRectRef.current).toBe(rect);
    expect(refs.wiringRef.current).toBe(SAMPLE_WIRING);
    expect(setWiring).toHaveBeenLastCalledWith(SAMPLE_WIRING);

    refs.pinchRef.current = {
      startDist: 100,
      startZoom: 1,
      startPanX: 0,
      startPanY: 0,
      startMidX: 50,
      startMidY: 50,
    };
    applyWiringUpdate(null, refs, setWiring);
    expect(refs.gestureRectRef.current).toBe(rect);
    expect(refs.wiringRef.current).toBeNull();

    refs.pinchRef.current = null;
    applyWiringUpdate(null, refs, setWiring);
    expect(refs.gestureRectRef.current).toBeNull();
  });

  it('ignores single-pointer drag and pan requests when two pointers are already active', () => {
    const activePointersRef = {
      current: new Map<number, Point>([
        [1, { x: 10, y: 10 }],
        [2, { x: 100, y: 10 }],
      ]),
    };
    const draggingNodeRef = { current: null as ActiveDragState | null };
    const panningRef = { current: null as ActivePanState | null };
    const panRef = { current: { x: 48, y: 48 } };

    beginNodeDrag(SAMPLE_NODE, 200, 200, { activePointersRef, draggingNodeRef });
    beginCanvasPan(200, 200, { activePointersRef, panRef, panningRef });

    expect(draggingNodeRef.current).toBeNull();
    expect(panningRef.current).toBeNull();

    activePointersRef.current.delete(2);
    beginNodeDrag(SAMPLE_NODE, 200, 200, { activePointersRef, draggingNodeRef });
    beginCanvasPan(200, 200, { activePointersRef, panRef, panningRef });

    expect(draggingNodeRef.current).toMatchObject({ id: 'n1', origX: 120, origY: 80 });
    expect(panningRef.current).toMatchObject({ origPanX: 48, origPanY: 48 });
  });

  it('cancels active node drag and pan when a second pointer transitions into pinch zoom', () => {
    const rect = makeContainerRect();
    const containerEl = document.createElement('div');
    vi.spyOn(containerEl, 'getBoundingClientRect').mockReturnValue(rect);

    const refs = {
      containerRef: { current: containerEl as HTMLDivElement | null },
      activePointersRef: { current: new Map<number, Point>() },
      draggingNodeRef: {
        current: {
          id: 'n1',
          startClientX: 100,
          startClientY: 100,
          origX: 120,
          origY: 80,
          lastX: 150,
          lastY: 110,
          hasMoved: true,
        } as ActiveDragState | null,
      },
      pendingCommitRef: {
        current: { pan: false, zoom: false, drag: true, wiring: false } as PendingViewportCommit,
      },
      panningRef: {
        current: {
          startClientX: 0,
          startClientY: 0,
          origPanX: 48,
          origPanY: 48,
        } as ActivePanState | null,
      },
      zoomRef: { current: 1.2 },
      panRef: { current: { x: 48, y: 48 } },
      gestureRectRef: { current: null as DOMRect | null },
      pinchRef: { current: null as ActivePinchState | null },
    };
    const setDragPreview = vi.fn();

    registerPointerDown(1, 200, 300, refs, setDragPreview);
    expect(refs.pinchRef.current).toBeNull();
    expect(setDragPreview).not.toHaveBeenCalled();

    registerPointerDown(2, 300, 300, refs, setDragPreview);
    expect(refs.draggingNodeRef.current).toBeNull();
    expect(refs.pendingCommitRef.current.drag).toBe(false);
    expect(refs.panningRef.current).toBeNull();
    expect(setDragPreview).toHaveBeenCalledWith(null);
    expect(refs.gestureRectRef.current).toBe(rect);
    expect(refs.pinchRef.current).toMatchObject({
      startDist: 100,
      startZoom: 1.2,
      startMidX: 250,
      startMidY: 300,
    });
  });
});
