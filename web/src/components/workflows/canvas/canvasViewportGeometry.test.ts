import { describe, expect, it } from 'vitest';
import type { WorkflowNode } from '../../../types/workflows';
import {
  applyDragPreviewToNodes,
  clampZoom,
  clientToCanvasPoint,
  computeFitViewTransform,
  computePanPosition,
  computePinchTransform,
  computeSnappedNodePosition,
  computeZoomAtClientPoint,
  DEFAULT_PAN,
} from './canvasViewportGeometry';

function makeNode(id: string, x: number, y: number): WorkflowNode {
  return {
    id,
    kind: 'trigger_manual',
    label: id,
    x,
    y,
    config: {},
    on_error: 'stop',
  };
}

describe('canvasViewportGeometry', () => {
  it('clamps zoom to [0.45, 1.6] and rounds to 2 decimals', () => {
    expect(clampZoom(0.1)).toBe(0.45);
    expect(clampZoom(2.5)).toBe(1.6);
    expect(clampZoom(1.126)).toBe(1.13);
  });

  it('converts client coordinates to canvas space and returns origin when rect is missing', () => {
    expect(clientToCanvasPoint(448, 298, null, { x: 48, y: 48 }, 1)).toEqual({ x: 0, y: 0 });
    expect(clientToCanvasPoint(448, 298, { left: 100, top: 50 }, { x: 48, y: 48 }, 2)).toEqual({
      x: 150,
      y: 100,
    });
  });

  it('computes cursor-anchored zoom and handles missing rect or unchanged zoom', () => {
    const noRect = computeZoomAtClientPoint(1, { x: 48, y: 48 }, 1.2, 400, 250, null);
    expect(noRect).toEqual({ zoom: 1.2, pan: { x: 48, y: 48 }, anchored: false });

    const unchanged = computeZoomAtClientPoint(1.6, { x: 48, y: 48 }, 2.0, 400, 250, {
      left: 100,
      top: 50,
    });
    expect(unchanged).toEqual({ zoom: 1.6, pan: { x: 48, y: 48 }, anchored: false });

    const anchored = computeZoomAtClientPoint(1, { x: 48, y: 48 }, 1.5, 400, 250, {
      left: 100,
      top: 50,
    });
    expect(anchored.anchored).toBe(true);
    expect(anchored.zoom).toBe(1.5);
    const px = 300;
    const py = 200;
    const worldXBefore = (px - 48) / 1;
    const worldYBefore = (py - 48) / 1;
    expect(worldXBefore * anchored.zoom + anchored.pan.x).toBeCloseTo(px, 5);
    expect(worldYBefore * anchored.zoom + anchored.pan.y).toBeCloseTo(py, 5);
  });

  it('computes pinch transform with and without bounding rect and ignores degenerate distances', () => {
    const pinch = {
      startDist: 100,
      startZoom: 1,
      startPanX: 48,
      startPanY: 48,
      startMidX: 500,
      startMidY: 350,
    };

    expect(computePinchTransform(pinch, { x: 500, y: 350 }, { x: 500, y: 350 }, null)).toBeNull();

    const noRect = computePinchTransform(pinch, { x: 425, y: 350 }, { x: 575, y: 350 }, null);
    expect(noRect).toEqual({ zoom: 1.5, pan: null });

    const withRect = computePinchTransform(
      pinch,
      { x: 430, y: 350 },
      { x: 570, y: 350 },
      { left: 100, top: 50 }
    );
    expect(withRect?.zoom).toBe(1.4);
    expect(withRect?.pan).not.toBeNull();
  });

  it('snaps dragged node positions to 10px grid and computes pan offsets', () => {
    const snapped = computeSnappedNodePosition(
      {
        id: 'n1',
        startClientX: 200,
        startClientY: 200,
        origX: 100,
        origY: 120,
        lastX: 100,
        lastY: 120,
        hasMoved: false,
      },
      234,
      216,
      1
    );
    expect(snapped).toEqual({ x: 130, y: 140 });

    const panned = computePanPosition(
      { startClientX: 300, startClientY: 300, origPanX: 48, origPanY: 48 },
      350,
      270
    );
    expect(panned).toEqual({ x: 98, y: 18 });
  });

  it('computes fit view transform for empty and populated graphs', () => {
    expect(computeFitViewTransform([], { width: 1000, height: 600 })).toEqual({
      pan: DEFAULT_PAN,
      zoom: 1,
      rawZoom: 1,
      isReset: true,
    });
    expect(computeFitViewTransform([makeNode('n1', 100, 100)], null).isReset).toBe(true);

    const fitted = computeFitViewTransform([makeNode('n1', 100, 120), makeNode('n2', 500, 260)], {
      width: 1000,
      height: 600,
    });
    expect(fitted.isReset).toBe(false);
    expect(fitted.zoom).toBeGreaterThanOrEqual(0.55);
    expect(fitted.zoom).toBeLessThanOrEqual(1.05);

    // Very wide graph clamps to FIT_VIEW_MIN_ZOOM (0.55)
    const wideFitted = computeFitViewTransform(
      [makeNode('n1', -400, -200), makeNode('n2', 3200, 1400)],
      { width: 800, height: 400 }
    );
    expect(wideFitted.isReset).toBe(false);
    expect(wideFitted.zoom).toBe(0.55);

    // Single compact node in a large viewport clamps to FIT_VIEW_MAX_ZOOM (1.05)
    const compactFitted = computeFitViewTransform([makeNode('n1', 0, 0)], {
      width: 2400,
      height: 1600,
    });
    expect(compactFitted.isReset).toBe(false);
    expect(compactFitted.zoom).toBe(1.05);
  });

  it('ignores pinch gestures with non-positive start distance and clamps pinch zoom bounds', () => {
    const zeroStartPinch = {
      startDist: 0,
      startZoom: 1,
      startPanX: 0,
      startPanY: 0,
      startMidX: 200,
      startMidY: 200,
    };
    expect(
      computePinchTransform(zeroStartPinch, { x: 100, y: 200 }, { x: 300, y: 200 }, null)
    ).toBeNull();

    const extremeZoomOut = computePinchTransform(
      {
        startDist: 200,
        startZoom: 0.6,
        startPanX: 20,
        startPanY: 20,
        startMidX: 300,
        startMidY: 300,
      },
      { x: 295, y: 300 },
      { x: 305, y: 300 },
      { left: 0, top: 0 }
    );
    expect(extremeZoomOut?.zoom).toBe(0.45);
  });

  it('applies drag preview only to the dragged node', () => {
    const nodes = [makeNode('n1', 100, 120), makeNode('n2', 500, 260)];
    expect(applyDragPreviewToNodes(nodes, null)).toBe(nodes);

    const previewed = applyDragPreviewToNodes(nodes, { id: 'n1', x: 140, y: 160 });
    expect(previewed[0]).toMatchObject({ id: 'n1', x: 140, y: 160 });
    expect(previewed[1]).toBe(nodes[1]);
  });
});
