import { act, renderHook } from '@testing-library/react';
import type { KeyboardEvent, PointerEvent as ReactPointerEvent } from 'react';
import { describe, expect, it, vi } from 'vitest';
import type { WorkflowEdge, WorkflowNode } from '../../../../types/workflows';
import type { WiringState } from '../canvasViewportGeometry';
import { formatPortLabel, useCanvasConnections } from './useCanvasConnections';
import { useCanvasDeletionHandlers } from './useCanvasDeletionHandlers';
import { isCanvasBackgroundTarget, useCanvasSurfaceHandlers } from './useCanvasSurfaceHandlers';
import { useWorkflowCanvasContextValue } from './useWorkflowCanvasContextValue';
import type { WorkflowCanvasContextValue } from '../workflowCanvasContext';

const triggerNode: WorkflowNode = {
  id: 'n1',
  kind: 'trigger_manual',
  label: '手动触发',
  x: 100,
  y: 100,
  config: {},
  on_error: 'stop',
};

const actionNode: WorkflowNode = {
  id: 'n2',
  kind: 'notify_message',
  label: '推送消息',
  x: 320,
  y: 100,
  config: {},
  on_error: 'continue',
};

const conditionNode: WorkflowNode = {
  id: 'n3',
  kind: 'condition_expr',
  label: '条件判断',
  x: 540,
  y: 100,
  config: {},
  on_error: 'stop',
};

describe('formatPortLabel', () => {
  it('formats true, false, and default output port labels', () => {
    expect(formatPortLabel('true')).toBe('True 分支');
    expect(formatPortLabel('false')).toBe('False 分支');
    expect(formatPortLabel('out')).toBe('输出端口');
  });
});

describe('useCanvasConnections', () => {
  it('toggles, cancels, validates, and completes connections', () => {
    const onConnect = vi.fn();
    const setWiring = vi.fn();
    const announce = vi.fn();
    const displayNodeById: Record<string, WorkflowNode> = {
      [triggerNode.id]: triggerNode,
      [actionNode.id]: actionNode,
      [conditionNode.id]: conditionNode,
    };
    const displayNodeByIdRef = { current: displayNodeById };
    const edges: WorkflowEdge[] = [{ id: 'e1', source: 'n1', source_port: 'out', target: 'n2' }];

    const { result, rerender } = renderHook(
      ({ nodesMap, wiring }) =>
        useCanvasConnections({
          edges,
          displayNodeById: nodesMap,
          displayNodeByIdRef,
          wiring,
          setWiring,
          onConnect,
          announce,
        }),
      {
        initialProps: {
          nodesMap: displayNodeById,
          wiring: {
            sourceId: 'n1',
            sourcePort: 'out',
            startClientX: 0,
            startClientY: 0,
            startX: 0,
            startY: 0,
            curX: 10,
            curY: 10,
            hasDragged: true,
          } as WiringState | null,
        },
      }
    );

    expect(result.current.activeWire).toEqual({ sourceId: 'n1', sourcePort: 'out' });

    act(() => {
      result.current.clearWiring();
    });
    expect(setWiring).toHaveBeenCalledWith(null);

    act(() => {
      result.current.togglePendingConnection(conditionNode, 'true');
    });
    expect(result.current.pendingConnection).toEqual({ sourceId: 'n3', sourcePort: 'true' });
    expect(result.current.pendingSourceNode).toBe(conditionNode);
    expect(announce).toHaveBeenLastCalledWith(
      '正在从「条件判断」True 分支连线，请选择目标节点左侧输入端口或按 Esc 取消'
    );

    act(() => {
      result.current.togglePendingConnection(conditionNode, 'true');
    });
    expect(result.current.pendingConnection).toBeNull();
    expect(announce).toHaveBeenLastCalledWith('已取消从「条件判断」连线');

    act(() => {
      result.current.togglePendingConnection(conditionNode, 'false');
    });
    act(() => {
      result.current.cancelPendingConnection();
    });
    expect(result.current.pendingConnection).toBeNull();
    expect(announce).toHaveBeenLastCalledWith('已取消连线');

    expect(result.current.completeConnection('n2', 'out', actionNode)).toBe(false);
    expect(announce).toHaveBeenLastCalledWith('不能将节点连接到自身');

    expect(result.current.completeConnection('n2', 'out', triggerNode)).toBe(false);
    expect(announce).toHaveBeenLastCalledWith('不能将连线指向触发器节点');

    expect(result.current.completeConnection('n1', 'out', actionNode)).toBe(false);
    expect(announce).toHaveBeenLastCalledWith('该连线已存在');

    act(() => {
      result.current.togglePendingConnection(conditionNode, 'true');
    });
    let connected = false;
    act(() => {
      connected = result.current.completeConnection('n3', 'true', actionNode);
    });
    expect(connected).toBe(true);
    expect(onConnect).toHaveBeenCalledWith('n3', 'true', 'n2');
    expect(result.current.pendingConnection).toBeNull();
    expect(announce).toHaveBeenLastCalledWith('已连接「条件判断」到「推送消息」');

    act(() => {
      result.current.togglePendingConnection(conditionNode, 'true');
    });
    expect(result.current.pendingConnection).toEqual({ sourceId: 'n3', sourcePort: 'true' });

    const nextNodesMap = { [triggerNode.id]: triggerNode, [actionNode.id]: actionNode };
    displayNodeByIdRef.current = nextNodesMap;
    rerender({ nodesMap: nextNodesMap, wiring: null });
    expect(result.current.pendingConnection).toBeNull();
    expect(result.current.activeWire).toBeNull();
  });
});

describe('useCanvasDeletionHandlers', () => {
  it('deletes nodes and edges, announces changes, and restores focus', () => {
    const rafCallbacks: FrameRequestCallback[] = [];
    const rafSpy = vi.spyOn(window, 'requestAnimationFrame').mockImplementation((cb) => {
      rafCallbacks.push(cb);
      return rafCallbacks.length;
    });

    try {
      const containerEl = document.createElement('div');
      const containerFocus = vi.spyOn(containerEl, 'focus');
      const node2El = document.createElement('div');
      const node2Focus = vi.spyOn(node2El, 'focus');
      const edge2El = document.createElementNS('http://www.w3.org/2000/svg', 'g');
      const edge2Focus = vi.spyOn(edge2El, 'focus');

      const onDeleteNode = vi.fn();
      const onDeleteEdge = vi.fn();
      const clearPendingConnection = vi.fn();
      const announce = vi.fn();

      const nodes = [triggerNode, actionNode];
      const edges: WorkflowEdge[] = [
        { id: 'e1', source: 'n1', source_port: 'out', target: 'n2' },
        { id: 'e2', source: 'n2', source_port: 'out', target: 'n3' },
      ];

      const { result } = renderHook(() =>
        useCanvasDeletionHandlers({
          nodes,
          edges,
          displayNodeByIdRef: {
            current: {
              [triggerNode.id]: triggerNode,
              [actionNode.id]: actionNode,
              [conditionNode.id]: conditionNode,
            },
          },
          nodeRefs: { current: { n2: node2El } },
          edgeRefs: { current: { e2: edge2El } },
          containerRef: { current: containerEl },
          pendingConnectionSourceId: 'n1',
          clearPendingConnection,
          onDeleteNode,
          onDeleteEdge,
          announce,
        })
      );

      act(() => {
        result.current.handleDeleteNode('n1');
      });
      expect(clearPendingConnection).toHaveBeenCalledTimes(1);
      expect(onDeleteNode).toHaveBeenCalledWith('n1');
      expect(announce).toHaveBeenLastCalledWith('已删除节点「手动触发」');
      rafCallbacks.shift()?.(0);
      expect(node2Focus).toHaveBeenCalledTimes(1);

      act(() => {
        result.current.handleDeleteEdge('e1');
      });
      expect(onDeleteEdge).toHaveBeenCalledWith('e1');
      expect(announce).toHaveBeenLastCalledWith('已删除「手动触发」到「推送消息」的连线');
      rafCallbacks.shift()?.(0);
      expect(edge2Focus).toHaveBeenCalledTimes(1);

      act(() => {
        result.current.handleDeleteEdge('missing');
      });
      expect(announce).toHaveBeenLastCalledWith('已删除连线');
      rafCallbacks.shift()?.(0);
      expect(containerFocus).toHaveBeenCalledTimes(1);

      // Deleting a node whose neighbor has no DOM ref falls back to container focus
      act(() => {
        result.current.handleDeleteNode('n2');
      });
      expect(onDeleteNode).toHaveBeenCalledWith('n2');
      rafCallbacks.shift()?.(0);
      expect(containerFocus).toHaveBeenCalledTimes(2);
    } finally {
      rafSpy.mockRestore();
    }
  });

  it('cancels pending focus animation frame on rapid deletion and unmount', () => {
    const cancelSpy = vi.spyOn(window, 'cancelAnimationFrame').mockImplementation(() => {});
    const rafSpy = vi.spyOn(window, 'requestAnimationFrame').mockImplementation(() => 42);

    try {
      const { result, unmount } = renderHook(() =>
        useCanvasDeletionHandlers({
          nodes: [triggerNode, actionNode],
          edges: [{ id: 'e1', source: 'n1', source_port: 'out', target: 'n2' }],
          displayNodeByIdRef: {
            current: { [triggerNode.id]: triggerNode, [actionNode.id]: actionNode },
          },
          nodeRefs: { current: {} },
          edgeRefs: { current: {} },
          containerRef: { current: document.createElement('div') },
          pendingConnectionSourceId: null,
          clearPendingConnection: vi.fn(),
          onDeleteNode: vi.fn(),
          onDeleteEdge: vi.fn(),
          announce: vi.fn(),
        })
      );

      act(() => {
        result.current.handleDeleteNode('n1');
        result.current.handleDeleteEdge('e1');
      });
      expect(cancelSpy).toHaveBeenCalledWith(42);

      unmount();
      expect(cancelSpy).toHaveBeenCalledTimes(2);
    } finally {
      rafSpy.mockRestore();
      cancelSpy.mockRestore();
    }
  });
});

describe('useCanvasSurfaceHandlers', () => {
  it('detects canvas background targets accurately', () => {
    const container = document.createElement('div');
    const bgChild = document.createElement('div');
    bgChild.dataset.canvasBg = '1';
    const nodeChild = document.createElement('div');

    expect(isCanvasBackgroundTarget(container, container)).toBe(true);
    expect(isCanvasBackgroundTarget(bgChild, container)).toBe(true);
    expect(isCanvasBackgroundTarget(nodeChild, container)).toBe(false);
    expect(isCanvasBackgroundTarget(null, container)).toBe(false);
  });

  it('handles auto layout, keyboard events, and background pointer pan initiation', () => {
    const cancelPendingConnection = vi.fn();
    const onSelectNode = vi.fn();
    const onSelectEdge = vi.fn();
    const onAutoLayout = vi.fn();
    const startPan = vi.fn();
    const panBy = vi.fn();
    const zoomBy = vi.fn();
    const fitView = vi.fn();
    const scheduleFitViewAfterLayout = vi.fn();

    const { result } = renderHook(() =>
      useCanvasSurfaceHandlers({
        hasPendingConnection: true,
        cancelPendingConnection,
        onSelectNode,
        onSelectEdge,
        onAutoLayout,
        startPan,
        panBy,
        zoomBy,
        fitView,
        scheduleFitViewAfterLayout,
      })
    );

    act(() => {
      result.current.handleAutoLayout();
    });
    expect(onAutoLayout).toHaveBeenCalledTimes(1);
    expect(scheduleFitViewAfterLayout).toHaveBeenCalledTimes(1);

    const container = document.createElement('div');
    const preventDefault = vi.fn();
    const stopPropagation = vi.fn();
    act(() => {
      result.current.handleCanvasKeyDown({
        key: 'Escape',
        target: container,
        currentTarget: container,
        preventDefault,
        stopPropagation,
      } as unknown as KeyboardEvent<HTMLDivElement>);
    });
    expect(cancelPendingConnection).toHaveBeenCalledTimes(1);

    const bgChild = document.createElement('div');
    bgChild.dataset.canvasBg = '1';
    act(() => {
      result.current.handleCanvasPointerDown({
        target: bgChild,
        currentTarget: container,
        clientX: 42,
        clientY: 84,
      } as unknown as ReactPointerEvent<HTMLDivElement>);
    });
    expect(onSelectNode).toHaveBeenCalledWith(null);
    expect(onSelectEdge).toHaveBeenCalledWith(null);
    expect(startPan).toHaveBeenCalledWith(42, 84);

    const nodeChild = document.createElement('div');
    act(() => {
      result.current.handleCanvasPointerDown({
        target: nodeChild,
        currentTarget: container,
        clientX: 10,
        clientY: 20,
      } as unknown as ReactPointerEvent<HTMLDivElement>);
    });
    expect(startPan).toHaveBeenCalledTimes(1);
  });
});

describe('useWorkflowCanvasContextValue', () => {
  it('memoizes the context object when dependencies are unchanged', () => {
    const props: WorkflowCanvasContextValue = {
      driveNameById: { d1: 'Drive 1' },
      taskNameById: { t1: 'Task 1' },
      pendingConnection: null,
      activeWire: null,
      suppressNextPortClickRef: { current: false },
      nodeRef: vi.fn(),
      onSelectNode: vi.fn(),
      onSelectEdge: vi.fn(),
      onStartDrag: vi.fn(),
      onMoveNode: vi.fn(),
      onDeleteNode: vi.fn(),
      onStartWiring: vi.fn(),
      onClearWiring: vi.fn(),
      onTogglePendingConnection: vi.fn(),
      onCompleteConnection: vi.fn(() => true),
      announce: vi.fn(),
    };

    const { result, rerender } = renderHook((p) => useWorkflowCanvasContextValue(p), {
      initialProps: props,
    });
    const first = result.current;

    rerender({ ...props });
    expect(result.current).toBe(first);

    rerender({ ...props, pendingConnection: { sourceId: 'n1', sourcePort: 'out' } });
    expect(result.current).not.toBe(first);
    expect(result.current.pendingConnection).toEqual({ sourceId: 'n1', sourcePort: 'out' });
  });
});
