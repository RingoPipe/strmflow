import type React from 'react';
import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { WorkflowNode } from '../../../types';
import { useCanvasViewport } from './useCanvasViewport';

function makeNodes(): WorkflowNode[] {
  return [
    {
      id: 'n1',
      kind: 'trigger_manual',
      label: 'Trigger',
      x: 100,
      y: 120,
      config: {},
      on_error: 'stop',
    },
    {
      id: 'n2',
      kind: 'notify_message',
      label: 'Notify',
      x: 500,
      y: 260,
      config: {},
      on_error: 'stop',
    },
  ];
}

function attachMockContainer(
  containerRef: React.MutableRefObject<HTMLDivElement | null>,
  rect = {
    x: 100,
    y: 50,
    left: 100,
    top: 50,
    right: 1100,
    bottom: 650,
    width: 1000,
    height: 600,
  }
) {
  const el = document.createElement('div');
  vi.spyOn(el, 'getBoundingClientRect').mockReturnValue({
    ...rect,
    toJSON: () => ({}),
  });
  containerRef.current = el;
  return el;
}

function fireWindowPointer(
  type: 'pointermove' | 'pointerup' | 'pointercancel',
  init: { pointerId?: number; clientX?: number; clientY?: number }
) {
  const ev = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    clientX: init.clientX ?? 0,
    clientY: init.clientY ?? 0,
  });
  Object.defineProperty(ev, 'pointerId', { value: init.pointerId ?? 1 });
  window.dispatchEvent(ev);
}

describe('useCanvasViewport', () => {
  it('clamps zoomBy within [0.45, 1.6] and pans with announcements via panBy', () => {
    const announce = vi.fn();
    const { result } = renderHook(() =>
      useCanvasViewport({ nodes: makeNodes(), onMoveNode: vi.fn(), announce })
    );

    expect(result.current.pan).toEqual({ x: 48, y: 48 });
    expect(result.current.zoom).toBe(1);

    act(() => {
      result.current.zoomBy(10);
    });
    expect(result.current.zoom).toBe(1.6);
    expect(announce).toHaveBeenLastCalledWith('画布缩放 160%');

    act(() => {
      result.current.zoomBy(-10);
    });
    expect(result.current.zoom).toBe(0.45);
    expect(announce).toHaveBeenLastCalledWith('画布缩放 45%');

    act(() => {
      result.current.panBy(40, -20, '向右平移');
    });
    expect(result.current.pan).toEqual({ x: 88, y: 28 });
    expect(announce).toHaveBeenLastCalledWith('向右平移，当前偏移 (88, 28)');
  });

  it('handles Ctrl/Meta wheel zoom anchored at cursor and ignores plain wheel events', () => {
    const { result } = renderHook(() =>
      useCanvasViewport({ nodes: makeNodes(), onMoveNode: vi.fn(), announce: vi.fn() })
    );
    attachMockContainer(result.current.containerRef);

    // Plain wheel without ctrl/meta is ignored
    const plainPrevent = vi.fn();
    act(() => {
      result.current.handleWheel({
        ctrlKey: false,
        metaKey: false,
        deltaY: -100,
        clientX: 400,
        clientY: 250,
        preventDefault: plainPrevent,
      } as unknown as React.WheelEvent<HTMLDivElement>);
    });
    expect(plainPrevent).not.toHaveBeenCalled();
    expect(result.current.zoom).toBe(1);

    // Ctrl+Wheel zooms in while keeping world point under cursor stable
    const clientX = 400;
    const clientY = 250;
    const px = clientX - 100;
    const py = clientY - 50;
    const worldXBefore = (px - result.current.pan.x) / result.current.zoom;
    const worldYBefore = (py - result.current.pan.y) / result.current.zoom;

    const ctrlPrevent = vi.fn();
    act(() => {
      result.current.handleWheel({
        ctrlKey: true,
        metaKey: false,
        deltaY: -120,
        clientX,
        clientY,
        preventDefault: ctrlPrevent,
      } as unknown as React.WheelEvent<HTMLDivElement>);
    });

    expect(ctrlPrevent).toHaveBeenCalledTimes(1);
    expect(result.current.zoom).toBe(1.08);
    expect(Math.abs(worldXBefore * result.current.zoom + result.current.pan.x - px)).toBeLessThan(
      0.01
    );
    expect(Math.abs(worldYBefore * result.current.zoom + result.current.pan.y - py)).toBeLessThan(
      0.01
    );
  });

  it('snaps dragged nodes to 10px grid, commits on pointerup, cancels on pointercancel, and pans canvas', () => {
    const onMoveNode = vi.fn();
    const nodes = makeNodes();
    const { result } = renderHook(() =>
      useCanvasViewport({ nodes, onMoveNode, announce: vi.fn() })
    );

    // Drag node n1 by (+34, +16) -> snapped (+30, +20) => (130, 140)
    act(() => {
      result.current.startNodeDrag(nodes[0], 200, 200);
      fireWindowPointer('pointermove', { clientX: 234, clientY: 216 });
    });
    expect(result.current.displayNodes[0]).toMatchObject({ id: 'n1', x: 130, y: 140 });
    expect(onMoveNode).not.toHaveBeenCalled();

    act(() => {
      fireWindowPointer('pointerup', { clientX: 234, clientY: 216 });
    });
    expect(onMoveNode).toHaveBeenCalledTimes(1);
    expect(onMoveNode).toHaveBeenCalledWith('n1', 130, 140);

    // Cancel drag does not commit
    act(() => {
      result.current.startNodeDrag(nodes[0], 200, 200);
      fireWindowPointer('pointermove', { clientX: 260, clientY: 260 });
      fireWindowPointer('pointercancel', { clientX: 260, clientY: 260 });
    });
    expect(onMoveNode).toHaveBeenCalledTimes(1);
    expect(result.current.displayNodes[0]).toMatchObject({ x: 100, y: 120 });

    // Canvas panning via startPan
    act(() => {
      result.current.startPan(300, 300);
      fireWindowPointer('pointermove', { clientX: 350, clientY: 270 });
      fireWindowPointer('pointerup', { clientX: 350, clientY: 270 });
    });
    expect(result.current.pan).toEqual({ x: 98, y: 18 });
  });

  it('tracks wiring drag threshold, converts coordinates to canvas space, and suppresses next port click', () => {
    vi.useFakeTimers();
    try {
      const { result } = renderHook(() =>
        useCanvasViewport({ nodes: makeNodes(), onMoveNode: vi.fn(), announce: vi.fn() })
      );
      attachMockContainer(result.current.containerRef);

      act(() => {
        result.current.setWiring({
          sourceId: 'n1',
          sourcePort: 'out',
          startClientX: 200,
          startClientY: 200,
          startX: 328,
          startY: 158,
          curX: 328,
          curY: 158,
          hasDragged: false,
        });
      });

      // Small move <= 4px should not activate hasDragged
      act(() => {
        fireWindowPointer('pointermove', { clientX: 202, clientY: 202 });
      });
      expect(result.current.wiring?.hasDragged).toBe(false);

      // Larger move converts client (448, 298) with rect(100,50) and pan(48,48) -> canvas (300, 200)
      act(() => {
        fireWindowPointer('pointermove', { clientX: 448, clientY: 298 });
      });
      expect(result.current.wiring?.hasDragged).toBe(true);
      expect(result.current.wiring?.curX).toBe(300);
      expect(result.current.wiring?.curY).toBe(200);

      // pointerup clears wiring and temporarily sets suppressNextPortClickRef
      act(() => {
        fireWindowPointer('pointerup', { clientX: 448, clientY: 298 });
      });
      expect(result.current.wiring).toBeNull();
      expect(result.current.suppressNextPortClickRef.current).toBe(true);

      act(() => {
        vi.runAllTimers();
      });
      expect(result.current.suppressNextPortClickRef.current).toBe(false);
    } finally {
      vi.useRealTimers();
    }
  });

  it('fits empty and populated graphs via fitView and scheduleFitViewAfterLayout', () => {
    const announce = vi.fn();
    const { result, rerender } = renderHook(
      ({ nodes }: { nodes: WorkflowNode[] }) =>
        useCanvasViewport({ nodes, onMoveNode: vi.fn(), announce }),
      { initialProps: { nodes: [] as WorkflowNode[] } }
    );
    attachMockContainer(result.current.containerRef);

    // Empty graph resets to default view
    act(() => {
      result.current.zoomBy(0.3);
      result.current.panBy(100, 100, '平移');
    });
    act(() => {
      result.current.fitView();
    });
    expect(result.current.pan).toEqual({ x: 48, y: 48 });
    expect(result.current.zoom).toBe(1);
    expect(announce).toHaveBeenLastCalledWith('已重置画布视野');

    // Populated graph centers bounding box after scheduled fit
    const nodes = makeNodes();
    rerender({ nodes });
    act(() => {
      result.current.scheduleFitViewAfterLayout();
    });
    expect(result.current.zoom).toBeGreaterThanOrEqual(0.55);
    expect(result.current.zoom).toBeLessThanOrEqual(1.05);
    expect(announce).toHaveBeenLastCalledWith(expect.stringMatching(/^已适配画布视野，缩放 \d+%$/));
  });
});
