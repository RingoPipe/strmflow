import { useState } from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { WorkflowEdge, WorkflowNode } from '../../../types/workflows';
import * as workflowHelpers from '../../../utils/workflowHelpers';
import { WorkflowCanvas } from '../../WorkflowCanvas';
import { CanvasControls } from './CanvasControls';
import { CanvasEdgesLayer } from './CanvasEdgesLayer';
import { CanvasNodeCard } from './CanvasNodeCard';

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
    restore: () => {
      rafSpy.mockRestore();
      cancelSpy.mockRestore();
    },
  };
}

function dispatchPointer(
  target: Window | Document | Node | Element,
  type: 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel',
  init: { pointerId?: number; clientX?: number; clientY?: number }
) {
  const ev = new MouseEvent(type, {
    bubbles: true,
    cancelable: true,
    clientX: init.clientX ?? 0,
    clientY: init.clientY ?? 0,
  });
  Object.defineProperty(ev, 'pointerId', { value: init.pointerId ?? 1 });
  fireEvent(target, ev);
}

function dispatchWheel(
  target: Window | Document | Node | Element,
  init: { ctrlKey?: boolean; deltaY?: number; clientX?: number; clientY?: number }
) {
  const ev = new WheelEvent('wheel', {
    bubbles: true,
    cancelable: true,
    ctrlKey: init.ctrlKey ?? false,
    deltaY: init.deltaY ?? 0,
    clientX: init.clientX ?? 0,
    clientY: init.clientY ?? 0,
  });
  fireEvent(target, ev);
}

function parseTransform(el: HTMLElement): { panX: number; panY: number; zoom: number } {
  const raw = el.style.transform;
  const match = raw.match(/translate\(([-\d.]+)px,\s*([-\d.]+)px\)\s*scale\(([-\d.]+)\)/);
  if (!match) {
    throw new Error(`Unexpected transform style: ${raw}`);
  }
  return {
    panX: Number(match[1]),
    panY: Number(match[2]),
    zoom: Number(match[3]),
  };
}

function makeSampleNodes(): WorkflowNode[] {
  return [
    {
      id: 'n1',
      kind: 'trigger_manual',
      label: '手动触发',
      x: 100,
      y: 100,
      config: {},
      on_error: 'stop',
    },
    {
      id: 'n2',
      kind: 'notify_message',
      label: '推送消息',
      x: 420,
      y: 220,
      config: { title: 'Hi', body: 'Done' },
      on_error: 'continue',
    },
  ];
}

describe('WorkflowCanvas drag commit, cursor-anchored zoom, pinch, and post-render fitView', () => {
  it('commits snapped node coordinates once on pointerup after 30 pointermove events', () => {
    const raf = installMockRaf();
    try {
      const onMoveNode = vi.fn();
      render(
        <WorkflowCanvas
          nodes={makeSampleNodes()}
          edges={[]}
          selectedNodeId={null}
          selectedEdgeId={null}
          nodeRunMap={{}}
          driveNameById={{}}
          taskNameById={{}}
          onSelectNode={vi.fn()}
          onSelectEdge={vi.fn()}
          onMoveNode={onMoveNode}
          onConnect={vi.fn()}
          onDeleteNode={vi.fn()}
          onDeleteEdge={vi.fn()}
          onAutoLayout={vi.fn()}
        />
      );

      const nodeCard = screen.getByRole('group', { name: /节点：手动触发/ });
      dispatchPointer(nodeCard, 'pointerdown', { pointerId: 1, clientX: 200, clientY: 200 });

      for (let i = 1; i <= 30; i++) {
        dispatchPointer(window, 'pointermove', {
          pointerId: 1,
          clientX: 200 + i * 5,
          clientY: 200 + i * 3,
        });
      }

      act(() => {
        raf.flushFrame();
      });

      // Zero parent state commits during the drag
      expect(onMoveNode).toHaveBeenCalledTimes(0);

      // Local preview reflects the dragged position (100 + 150 = 250, 100 + 90 = 190)
      expect(nodeCard.style.left).toBe('250px');
      expect(nodeCard.style.top).toBe('190px');

      dispatchPointer(window, 'pointerup', { pointerId: 1, clientX: 350, clientY: 290 });

      // Exactly one commit on pointerup with snapped coordinates
      expect(onMoveNode).toHaveBeenCalledTimes(1);
      expect(onMoveNode).toHaveBeenCalledWith('n1', 250, 190);
    } finally {
      raf.restore();
    }
  });

  it('clears drag preview without committing coordinates on pointercancel', () => {
    const raf = installMockRaf();
    try {
      const onMoveNode = vi.fn();
      render(
        <WorkflowCanvas
          nodes={makeSampleNodes()}
          edges={[]}
          selectedNodeId={null}
          selectedEdgeId={null}
          nodeRunMap={{}}
          driveNameById={{}}
          taskNameById={{}}
          onSelectNode={vi.fn()}
          onSelectEdge={vi.fn()}
          onMoveNode={onMoveNode}
          onConnect={vi.fn()}
          onDeleteNode={vi.fn()}
          onDeleteEdge={vi.fn()}
          onAutoLayout={vi.fn()}
        />
      );

      const nodeCard = screen.getByRole('group', { name: /节点：手动触发/ });
      dispatchPointer(nodeCard, 'pointerdown', { pointerId: 1, clientX: 200, clientY: 200 });
      dispatchPointer(window, 'pointermove', { pointerId: 1, clientX: 280, clientY: 260 });

      act(() => {
        raf.flushFrame();
      });

      // Local preview reflects the dragged position before cancellation
      expect(nodeCard.style.left).toBe('180px');
      expect(nodeCard.style.top).toBe('160px');

      dispatchPointer(window, 'pointercancel', { pointerId: 1, clientX: 280, clientY: 260 });

      // Aborted gesture clears drag preview back to original coordinates without committing
      expect(onMoveNode).not.toHaveBeenCalled();
      expect(nodeCard.style.left).toBe('100px');
      expect(nodeCard.style.top).toBe('100px');
    } finally {
      raf.restore();
    }
  });

  it('anchors Ctrl+Wheel zoom around the pointer and supports two-pointer touch pinch', () => {
    const raf = installMockRaf();
    try {
      render(
        <WorkflowCanvas
          nodes={makeSampleNodes()}
          edges={[]}
          selectedNodeId={null}
          selectedEdgeId={null}
          nodeRunMap={{}}
          driveNameById={{}}
          taskNameById={{}}
          onSelectNode={vi.fn()}
          onSelectEdge={vi.fn()}
          onMoveNode={vi.fn()}
          onConnect={vi.fn()}
          onDeleteNode={vi.fn()}
          onDeleteEdge={vi.fn()}
          onAutoLayout={vi.fn()}
        />
      );

      const canvas = screen.getByRole('region', { name: '工作流画布' });
      expect(canvas.className).toContain('touch-none');

      vi.spyOn(canvas, 'getBoundingClientRect').mockReturnValue({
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

      const transformLayer = screen.getByTestId('workflow-canvas-transform');
      const before = parseTransform(transformLayer);

      // Pointer at clientX=400, clientY=250 -> local (300, 200)
      const clientX = 400;
      const clientY = 250;
      const localX = clientX - 100;
      const localY = clientY - 50;
      const worldXBefore = (localX - before.panX) / before.zoom;
      const worldYBefore = (localY - before.panY) / before.zoom;

      dispatchWheel(canvas, { ctrlKey: true, deltaY: -120, clientX, clientY });

      const afterWheel = parseTransform(transformLayer);
      expect(afterWheel.zoom).toBeGreaterThan(before.zoom);
      const screenXAfter = worldXBefore * afterWheel.zoom + afterWheel.panX;
      const screenYAfter = worldYBefore * afterWheel.zoom + afterWheel.panY;
      expect(Math.abs(screenXAfter - localX)).toBeLessThanOrEqual(1);
      expect(Math.abs(screenYAfter - localY)).toBeLessThanOrEqual(1);

      // Two-pointer pinch zoom out/in around midpoint (500, 350) -> local (400, 300)
      const pinchMidClientX = 500;
      const pinchMidClientY = 350;
      const pinchLocalX = pinchMidClientX - 100;
      const pinchLocalY = pinchMidClientY - 50;
      const pinchWorldX = (pinchLocalX - afterWheel.panX) / afterWheel.zoom;
      const pinchWorldY = (pinchLocalY - afterWheel.panY) / afterWheel.zoom;

      dispatchPointer(canvas, 'pointerdown', { pointerId: 10, clientX: 450, clientY: 350 });
      dispatchPointer(canvas, 'pointerdown', { pointerId: 11, clientX: 550, clientY: 350 });
      // Spread fingers from distance 100 to distance 140
      dispatchPointer(window, 'pointermove', { pointerId: 10, clientX: 430, clientY: 350 });
      dispatchPointer(window, 'pointermove', { pointerId: 11, clientX: 570, clientY: 350 });

      act(() => {
        raf.flushFrame();
      });

      const afterPinch = parseTransform(transformLayer);
      expect(afterPinch.zoom).toBeGreaterThan(afterWheel.zoom);
      const pinchScreenX = pinchWorldX * afterPinch.zoom + afterPinch.panX;
      const pinchScreenY = pinchWorldY * afterPinch.zoom + afterPinch.panY;
      expect(Math.abs(pinchScreenX - pinchLocalX)).toBeLessThanOrEqual(1);
      expect(Math.abs(pinchScreenY - pinchLocalY)).toBeLessThanOrEqual(1);

      dispatchPointer(window, 'pointerup', { pointerId: 10, clientX: 430, clientY: 350 });
      dispatchPointer(window, 'pointerup', { pointerId: 11, clientX: 570, clientY: 350 });
    } finally {
      raf.restore();
    }
  });

  it('fits the post-layout bounding box after auto-layout without stale coordinates and includes dark-mode hover styles on node delete button', () => {
    function Harness() {
      const [nodes, setNodes] = useState<WorkflowNode[]>([
        {
          id: 'n1',
          kind: 'trigger_manual',
          label: 'A',
          x: 2400,
          y: 1800,
          config: {},
          on_error: 'stop',
        },
        {
          id: 'n2',
          kind: 'notify_message',
          label: 'B',
          x: 2900,
          y: 2100,
          config: {},
          on_error: 'stop',
        },
      ]);
      const edges: WorkflowEdge[] = [{ id: 'e1', source: 'n1', source_port: 'out', target: 'n2' }];
      return (
        <WorkflowCanvas
          nodes={nodes}
          edges={edges}
          selectedNodeId="n1"
          selectedEdgeId={null}
          nodeRunMap={{}}
          driveNameById={{}}
          taskNameById={{}}
          onSelectNode={vi.fn()}
          onSelectEdge={vi.fn()}
          onMoveNode={vi.fn()}
          onConnect={vi.fn()}
          onDeleteNode={vi.fn()}
          onDeleteEdge={vi.fn()}
          onAutoLayout={() => setNodes((prev) => workflowHelpers.autoLayoutGraph(prev, edges))}
        />
      );
    }

    render(<Harness />);

    // Semantic danger hover styles on node delete button
    const deleteBtn = screen.getByRole('button', { name: '删除节点 A' });
    expect(deleteBtn.className).toContain('hover:bg-surface-danger');
    expect(deleteBtn.className).toContain('hover:text-ink-danger');

    const canvas = screen.getByRole('region', { name: '工作流画布' });
    vi.spyOn(canvas, 'getBoundingClientRect').mockReturnValue({
      x: 0,
      y: 0,
      left: 0,
      top: 0,
      right: 1000,
      bottom: 600,
      width: 1000,
      height: 600,
      toJSON: () => ({}),
    });

    fireEvent.click(screen.getByRole('button', { name: '自动排版' }));

    // Post-layout nodes are at (40, 50) and (352, 50). fitView should center them cleanly (positive panX, panY)
    const transformLayer = screen.getByTestId('workflow-canvas-transform');
    const afterLayout = parseTransform(transformLayer);
    expect(afterLayout.panX).toBeGreaterThan(0);
    expect(afterLayout.panY).toBeGreaterThan(0);
  });

  it('skips redundant child layer re-renders on pan, zoom, single-node drag, and wiring moves', () => {
    const raf = installMockRaf();
    const nodeCardRenderSpy = vi.spyOn(
      CanvasNodeCard as unknown as { type: (...args: unknown[]) => unknown },
      'type'
    );
    const edgesLayerRenderSpy = vi.spyOn(
      CanvasEdgesLayer as unknown as { type: (...args: unknown[]) => unknown },
      'type'
    );
    const controlsRenderSpy = vi.spyOn(
      CanvasControls as unknown as { type: (...args: unknown[]) => unknown },
      'type'
    );
    const outputOffsetSpy = vi.spyOn(workflowHelpers, 'getOutputPortOffset');

    try {
      const nodes = makeSampleNodes();
      const edges: WorkflowEdge[] = [{ id: 'e1', source: 'n1', source_port: 'out', target: 'n2' }];
      const nodeRunMap = {};
      const driveNameById = {};
      const taskNameById = {};
      const onSelectNode = vi.fn();
      const onSelectEdge = vi.fn();
      const onMoveNode = vi.fn();
      const onConnect = vi.fn();
      const onDeleteNode = vi.fn();
      const onDeleteEdge = vi.fn();
      const onAutoLayout = vi.fn();

      render(
        <WorkflowCanvas
          nodes={nodes}
          edges={edges}
          selectedNodeId={null}
          selectedEdgeId={null}
          nodeRunMap={nodeRunMap}
          driveNameById={driveNameById}
          taskNameById={taskNameById}
          onSelectNode={onSelectNode}
          onSelectEdge={onSelectEdge}
          onMoveNode={onMoveNode}
          onConnect={onConnect}
          onDeleteNode={onDeleteNode}
          onDeleteEdge={onDeleteEdge}
          onAutoLayout={onAutoLayout}
        />
      );

      const canvas = screen.getByRole('region', { name: '工作流画布' });
      const rectSpy = vi.spyOn(canvas, 'getBoundingClientRect').mockReturnValue({
        x: 0,
        y: 0,
        left: 0,
        top: 0,
        right: 1000,
        bottom: 600,
        width: 1000,
        height: 600,
        toJSON: () => ({}),
      });

      // Reset spies after initial mount
      nodeCardRenderSpy.mockClear();
      edgesLayerRenderSpy.mockClear();
      controlsRenderSpy.mockClear();
      outputOffsetSpy.mockClear();

      // Panning burst triggers zero CanvasNodeCard, CanvasEdgesLayer, or CanvasControls re-renders
      dispatchPointer(canvas, 'pointerdown', { pointerId: 1, clientX: 200, clientY: 200 });
      for (let i = 1; i <= 10; i++) {
        dispatchPointer(window, 'pointermove', {
          pointerId: 1,
          clientX: 200 + i * 5,
          clientY: 200 + i * 3,
        });
      }
      act(() => {
        raf.flushFrame();
      });
      dispatchPointer(window, 'pointerup', { pointerId: 1, clientX: 250, clientY: 230 });

      expect(nodeCardRenderSpy).toHaveBeenCalledTimes(0);
      expect(edgesLayerRenderSpy).toHaveBeenCalledTimes(0);
      expect(controlsRenderSpy).toHaveBeenCalledTimes(0);

      // Ctrl+Wheel zoom triggers zero CanvasNodeCard or CanvasEdgesLayer re-renders
      dispatchWheel(canvas, { ctrlKey: true, deltaY: -120, clientX: 400, clientY: 300 });
      expect(nodeCardRenderSpy).toHaveBeenCalledTimes(0);
      expect(edgesLayerRenderSpy).toHaveBeenCalledTimes(0);
      expect(controlsRenderSpy).toHaveBeenCalledTimes(1);

      // Single-node drag re-renders only the dragged CanvasNodeCard (n1) and zero CanvasControls
      controlsRenderSpy.mockClear();
      const nodeCard1 = screen.getByRole('button', { name: /节点：手动触发/ });
      dispatchPointer(nodeCard1, 'pointerdown', { pointerId: 2, clientX: 200, clientY: 200 });
      for (let i = 1; i <= 10; i++) {
        dispatchPointer(window, 'pointermove', {
          pointerId: 2,
          clientX: 200 + i * 10,
          clientY: 200 + i * 10,
        });
      }
      act(() => {
        raf.flushFrame();
      });

      const renderedNodeIds = nodeCardRenderSpy.mock.calls.map(
        (call) => (call[0] as { node: WorkflowNode }).node.id
      );
      expect(renderedNodeIds).toEqual(['n1']);
      expect(controlsRenderSpy).toHaveBeenCalledTimes(0);

      dispatchPointer(window, 'pointercancel', { pointerId: 2, clientX: 300, clientY: 300 });

      // Wiring pointermove burst after drag threshold does not re-render CanvasNodeCard
      //    and does not recompute static edges in CanvasEdgesLayer
      nodeCardRenderSpy.mockClear();
      edgesLayerRenderSpy.mockClear();
      controlsRenderSpy.mockClear();
      outputOffsetSpy.mockClear();
      rectSpy.mockClear();

      const outputPort = screen.getByRole('button', { name: '从 手动触发 输出端口连线' });
      dispatchPointer(outputPort, 'pointerdown', { pointerId: 3, clientX: 300, clientY: 140 });
      // Initial pointermove crosses >4px drag threshold and sets activeWire once
      dispatchPointer(window, 'pointermove', { pointerId: 3, clientX: 340, clientY: 160 });
      act(() => {
        raf.flushFrame();
      });

      nodeCardRenderSpy.mockClear();
      outputOffsetSpy.mockClear();

      // Subsequent wiring moves only update coordinates -> zero CanvasNodeCard renders & zero static edge recomputations
      for (let frame = 1; frame <= 5; frame++) {
        dispatchPointer(window, 'pointermove', {
          pointerId: 3,
          clientX: 340 + frame * 15,
          clientY: 160 + frame * 10,
        });
        act(() => {
          raf.flushFrame();
        });
      }

      expect(nodeCardRenderSpy).toHaveBeenCalledTimes(0);
      expect(controlsRenderSpy).toHaveBeenCalledTimes(0);
      expect(outputOffsetSpy).toHaveBeenCalledTimes(0);
      expect(rectSpy).toHaveBeenCalledTimes(1);

      dispatchPointer(window, 'pointerup', { pointerId: 3, clientX: 415, clientY: 210 });
    } finally {
      outputOffsetSpy.mockRestore();
      controlsRenderSpy.mockRestore();
      edgesLayerRenderSpy.mockRestore();
      nodeCardRenderSpy.mockRestore();
      raf.restore();
    }
  });
});
