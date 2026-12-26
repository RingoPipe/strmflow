import React from 'react';
import { act, render, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { WorkflowNode } from '../../../types/workflows';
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

function installMockRaf() {
  let nextId = 1;
  const queue = new Map<number, FrameRequestCallback>();
  const rafSpy = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
    const id = nextId++;
    queue.set(id, cb);
    return id;
  });
  const cancelSpy = vi.spyOn(window, 'cancelAnimationFrame').mockImplementation((id) => {
    queue.delete(id);
  });

  const flushFrame = () => {
    const entries = Array.from(queue.entries());
    queue.clear();
    for (const [, cb] of entries) {
      cb(performance.now());
    }
  };

  return {
    rafSpy,
    cancelSpy,
    flushFrame,
    pendingCount: () => queue.size,
    restore: () => {
      rafSpy.mockRestore();
      cancelSpy.mockRestore();
    },
  };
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

  it('handles Ctrl/Meta wheel zoom anchored at cursor via native non-passive listener and ignores plain wheel events', () => {
    let viewport!: ReturnType<typeof useCanvasViewport>;
    function ViewportHost() {
      viewport = useCanvasViewport({ nodes: makeNodes(), onMoveNode: vi.fn(), announce: vi.fn() });
      return React.createElement('div', { ref: viewport.containerRef, 'data-testid': 'vp-host' });
    }

    const addListenerSpy = vi.spyOn(HTMLDivElement.prototype, 'addEventListener');
    const { getByTestId, unmount } = render(React.createElement(ViewportHost));
    const host = getByTestId('vp-host') as HTMLDivElement;

    expect(addListenerSpy).toHaveBeenCalledWith('wheel', expect.any(Function), { passive: false });
    addListenerSpy.mockRestore();

    vi.spyOn(host, 'getBoundingClientRect').mockReturnValue({
      x: 100,
      y: 50,
      left: 100,
      top: 50,
      right: 1100,
      bottom: 650,
      width: 1000,
      height: 600,
      toJSON: () => ({}),
    });

    // Plain wheel without ctrl/meta is ignored and does not prevent default
    const plainEvent = new WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      ctrlKey: false,
      metaKey: false,
      deltaY: -100,
      clientX: 400,
      clientY: 250,
    });
    act(() => {
      host.dispatchEvent(plainEvent);
    });
    expect(plainEvent.defaultPrevented).toBe(false);
    expect(viewport.zoom).toBe(1);

    // Ctrl+Wheel zooms in while keeping world point under cursor stable
    const clientX = 400;
    const clientY = 250;
    const px = clientX - 100;
    const py = clientY - 50;
    const worldXBefore = (px - viewport.pan.x) / viewport.zoom;
    const worldYBefore = (py - viewport.pan.y) / viewport.zoom;

    const ctrlEvent = new WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      ctrlKey: true,
      metaKey: false,
      deltaY: -120,
      clientX,
      clientY,
    });
    act(() => {
      host.dispatchEvent(ctrlEvent);
    });

    expect(ctrlEvent.defaultPrevented).toBe(true);
    expect(viewport.zoom).toBe(1.08);
    expect(Math.abs(worldXBefore * viewport.zoom + viewport.pan.x - px)).toBeLessThan(0.01);
    expect(Math.abs(worldYBefore * viewport.zoom + viewport.pan.y - py)).toBeLessThan(0.01);

    // Meta+Wheel zooms out and prevents default
    const metaEvent = new WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      ctrlKey: false,
      metaKey: true,
      deltaY: 120,
      clientX,
      clientY,
    });
    act(() => {
      host.dispatchEvent(metaEvent);
    });

    expect(metaEvent.defaultPrevented).toBe(true);
    expect(viewport.zoom).toBe(0.99);

    // Wheel zoom at MAX_ZOOM ceiling keeps zoom clamped and leaves pan unchanged
    act(() => {
      viewport.zoomBy(10);
    });
    expect(viewport.zoom).toBe(1.6);
    const panAtMaxZoom = { ...viewport.pan };
    const clampedWheelEvent = new WheelEvent('wheel', {
      bubbles: true,
      cancelable: true,
      ctrlKey: true,
      deltaY: -120,
      clientX: 200,
      clientY: 200,
    });
    act(() => {
      host.dispatchEvent(clampedWheelEvent);
    });
    expect(viewport.zoom).toBe(1.6);
    expect(viewport.pan).toEqual(panAtMaxZoom);

    unmount();
  });

  it('snaps dragged nodes to 10px grid, commits on pointerup, cancels on pointercancel, and pans canvas', () => {
    const raf = installMockRaf();
    try {
      const onMoveNode = vi.fn();
      const nodes = makeNodes();
      const { result } = renderHook(() =>
        useCanvasViewport({ nodes, onMoveNode, announce: vi.fn() })
      );

      // Drag node n1 by (+34, +16) -> snapped (+30, +20) => (130, 140)
      act(() => {
        result.current.startNodeDrag(nodes[0], 200, 200);
        fireWindowPointer('pointermove', { clientX: 234, clientY: 216 });
        raf.flushFrame();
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
        raf.flushFrame();
        fireWindowPointer('pointercancel', { clientX: 260, clientY: 260 });
      });
      expect(onMoveNode).toHaveBeenCalledTimes(1);
      expect(result.current.displayNodes[0]).toMatchObject({ x: 100, y: 120 });

      // Canvas panning via startPan (pointerup flushes pending pan even without intermediate rAF)
      act(() => {
        result.current.startPan(300, 300);
        fireWindowPointer('pointermove', { clientX: 350, clientY: 270 });
        fireWindowPointer('pointerup', { clientX: 350, clientY: 270 });
      });
      expect(result.current.pan).toEqual({ x: 98, y: 18 });
    } finally {
      raf.restore();
    }
  });

  it('tracks wiring drag threshold, converts coordinates to canvas space, and suppresses next port click', () => {
    vi.useFakeTimers();
    const raf = installMockRaf();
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
        raf.flushFrame();
      });
      expect(result.current.wiring?.hasDragged).toBe(false);

      // Larger move converts client (448, 298) with rect(100,50) and pan(48,48) -> canvas (300, 200)
      act(() => {
        fireWindowPointer('pointermove', { clientX: 448, clientY: 298 });
        raf.flushFrame();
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
      raf.restore();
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

  it('coalesces bursts of pointermove events to one rAF commit and caches getBoundingClientRect per gesture', () => {
    const raf = installMockRaf();
    try {
      let renderCount = 0;
      const { result } = renderHook(() => {
        renderCount += 1;
        return useCanvasViewport({ nodes: makeNodes(), onMoveNode: vi.fn(), announce: vi.fn() });
      });
      const container = attachMockContainer(result.current.containerRef);
      const rectSpy = vi.mocked(container.getBoundingClientRect);

      // Burst of 20 pan pointermove events schedules only 1 rAF and 1 re-render
      const rendersBeforePan = renderCount;
      act(() => {
        result.current.startPan(100, 100);
        for (let i = 1; i <= 20; i++) {
          fireWindowPointer('pointermove', { clientX: 100 + i * 3, clientY: 100 + i * 2 });
        }
      });
      expect(raf.rafSpy).toHaveBeenCalledTimes(1);
      expect(renderCount).toBe(rendersBeforePan);

      act(() => {
        raf.flushFrame();
      });
      expect(renderCount).toBe(rendersBeforePan + 1);
      expect(result.current.pan).toEqual({ x: 108, y: 88 });

      act(() => {
        fireWindowPointer('pointerup', { clientX: 160, clientY: 140 });
      });

      // Burst of 15 wiring pointermove events reads getBoundingClientRect once when wiring starts
      rectSpy.mockClear();
      raf.rafSpy.mockClear();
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
      expect(rectSpy).toHaveBeenCalledTimes(1);

      // Cross >4px drag threshold once so hasDragged activates immediately for fast drop gestures
      act(() => {
        fireWindowPointer('pointermove', { clientX: 210, clientY: 205 });
      });
      expect(result.current.wiring?.hasDragged).toBe(true);
      expect(rectSpy).toHaveBeenCalledTimes(1);

      const rendersBeforeWireMove = renderCount;
      act(() => {
        for (let i = 1; i <= 15; i++) {
          fireWindowPointer('pointermove', { clientX: 210 + i * 10, clientY: 205 + i * 5 });
        }
      });
      expect(raf.rafSpy).toHaveBeenCalledTimes(1);
      expect(rectSpy).toHaveBeenCalledTimes(1);
      expect(renderCount).toBe(rendersBeforeWireMove);

      act(() => {
        raf.flushFrame();
      });
      expect(renderCount).toBe(rendersBeforeWireMove + 1);
      expect(result.current.wiring?.hasDragged).toBe(true);
      expect(rectSpy).toHaveBeenCalledTimes(1);

      act(() => {
        fireWindowPointer('pointerup', { clientX: 350, clientY: 275 });
      });

      // Burst of 12 pinch-zoom pointermove events reads getBoundingClientRect once at pinch start
      rectSpy.mockClear();
      raf.rafSpy.mockClear();
      act(() => {
        result.current.trackPointerDown(10, 450, 350);
        result.current.trackPointerDown(11, 550, 350);
      });
      expect(rectSpy).toHaveBeenCalledTimes(1);

      const rendersBeforePinch = renderCount;
      act(() => {
        for (let i = 1; i <= 6; i++) {
          fireWindowPointer('pointermove', { pointerId: 10, clientX: 450 - i * 4, clientY: 350 });
          fireWindowPointer('pointermove', { pointerId: 11, clientX: 550 + i * 4, clientY: 350 });
        }
      });
      expect(raf.rafSpy).toHaveBeenCalledTimes(1);
      expect(rectSpy).toHaveBeenCalledTimes(1);
      expect(renderCount).toBe(rendersBeforePinch);

      act(() => {
        raf.flushFrame();
      });
      expect(renderCount).toBe(rendersBeforePinch + 1);
      expect(result.current.zoom).toBeGreaterThan(1);
      expect(rectSpy).toHaveBeenCalledTimes(1);

      act(() => {
        fireWindowPointer('pointerup', { pointerId: 10, clientX: 426, clientY: 350 });
        fireWindowPointer('pointerup', { pointerId: 11, clientX: 574, clientY: 350 });
      });
    } finally {
      raf.restore();
    }
  });

  it('cancels pending frames on pointercancel and unmount, and flushes pending zoom/pan on pointerup', () => {
    const raf = installMockRaf();
    try {
      const nodes = makeNodes();
      const { result, unmount } = renderHook(() =>
        useCanvasViewport({ nodes, onMoveNode: vi.fn(), announce: vi.fn() })
      );
      attachMockContainer(result.current.containerRef);

      // pointercancel before rAF fires cancels queued frame so stale preview cannot appear
      act(() => {
        result.current.startNodeDrag(nodes[0], 200, 200);
        fireWindowPointer('pointermove', { clientX: 280, clientY: 260 });
      });
      expect(raf.pendingCount()).toBe(1);

      act(() => {
        fireWindowPointer('pointercancel', { clientX: 280, clientY: 260 });
      });
      expect(raf.cancelSpy).toHaveBeenCalledTimes(1);
      expect(raf.pendingCount()).toBe(0);
      expect(result.current.displayNodes[0]).toMatchObject({ x: 100, y: 120 });

      // Fast pinch gesture ending with pointerup before rAF flushes final zoom and pan
      act(() => {
        result.current.trackPointerDown(20, 450, 350);
        result.current.trackPointerDown(21, 550, 350);
        fireWindowPointer('pointermove', { pointerId: 20, clientX: 430, clientY: 350 });
        fireWindowPointer('pointermove', { pointerId: 21, clientX: 570, clientY: 350 });
        fireWindowPointer('pointerup', { pointerId: 20, clientX: 430, clientY: 350 });
        fireWindowPointer('pointerup', { pointerId: 21, clientX: 570, clientY: 350 });
      });
      expect(raf.pendingCount()).toBe(0);
      expect(result.current.zoom).toBe(1.4);

      // Unmount mid-gesture cancels queued animation frame
      act(() => {
        result.current.startPan(200, 200);
        fireWindowPointer('pointermove', { clientX: 240, clientY: 240 });
      });
      expect(raf.pendingCount()).toBe(1);

      unmount();
      expect(raf.pendingCount()).toBe(0);
    } finally {
      raf.restore();
    }
  });
});
