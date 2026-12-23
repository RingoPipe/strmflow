import { describe, expect, it, vi } from 'vitest';
import type { PendingViewportCommit, Point } from './canvasViewportGeometry';
import {
  createPinchStateFromPointers,
  reconcilePendingViewportOnPointerEnd,
} from './canvasPointerGestureState';

describe('canvasPointerGestureState', () => {
  it('returns null from createPinchStateFromPointers when fewer than two pointers or zero distance', () => {
    const single = new Map<number, Point>([[1, { x: 10, y: 20 }]]);
    expect(createPinchStateFromPointers(single, 1, { x: 0, y: 0 })).toBeNull();

    const overlapping = new Map<number, Point>([
      [1, { x: 50, y: 50 }],
      [2, { x: 50, y: 50 }],
    ]);
    expect(createPinchStateFromPointers(overlapping, 1, { x: 0, y: 0 })).toBeNull();
  });

  it('rolls back pending zoom and pan refs when pointer gesture is cancelled', () => {
    const pendingCommitRef = {
      current: { pan: true, zoom: true, drag: true, wiring: true } as PendingViewportCommit,
    };
    const zoomRef = { current: 1.4 };
    const panRef = { current: { x: 200, y: 150 } };

    const setZoom = vi.fn((updater) => {
      if (typeof updater === 'function') updater(1.0);
    });
    const setPan = vi.fn((updater) => {
      if (typeof updater === 'function') updater({ x: 48, y: 48 });
    });

    reconcilePendingViewportOnPointerEnd(
      false,
      { pendingCommitRef, zoomRef, panRef },
      { setZoom, setPan }
    );

    expect(pendingCommitRef.current).toEqual({
      pan: false,
      zoom: false,
      drag: false,
      wiring: false,
    });
    expect(zoomRef.current).toBe(1.0);
    expect(panRef.current).toEqual({ x: 48, y: 48 });
  });
});
