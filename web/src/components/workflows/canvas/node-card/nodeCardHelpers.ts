import type { WorkflowNode, WorkflowNodeRun } from '../../../../types/workflows';
import { getOutputPortOffset } from '../../../../utils/workflowHelpers';
import type { WiringState } from '../useCanvasViewport';
import type { ActiveWire } from '../workflowCanvasContext';

export type NodeOutputPort = 'out' | 'true' | 'false';

export const NODE_PORT_HIT_SIZE = 'max(24px, calc(24px / var(--canvas-zoom, 1)))';

export interface NodePortConnectionState {
  isPendingTarget: boolean;
  isPendingOut: boolean;
  isPendingTrue: boolean;
  isPendingFalse: boolean;
}

export function getNodeRunRingClass(run?: WorkflowNodeRun): string {
  if (run?.status === 'success') {
    return 'ring-2 ring-emerald-500/70';
  }
  if (run?.status === 'failed') {
    return 'ring-2 ring-rose-500/80';
  }
  if (run?.status === 'skipped') {
    return 'border-dashed';
  }
  return '';
}

export function getNodeCardClassName(isSelected: boolean, run?: WorkflowNodeRun): string {
  const isSkipped = run?.status === 'skipped';
  const runRing = getNodeRunRingClass(run);
  return `group absolute rounded-xl border ${
    isSkipped ? 'bg-surface-subtle' : 'bg-surface-card'
  } transition-colors cursor-move ${
    isSelected
      ? 'border-ink-success ring-2 ring-emerald-500/20 shadow-sm'
      : 'border-workflow-node-border hover:border-workflow-node-border-hover'
  } ${runRing}`;
}

export function getNodeCardAriaLabel(node: WorkflowNode, metaLabel: string): string {
  return `节点：${node.label}，${metaLabel}，坐标 (${node.x}, ${node.y})`;
}

export function getNodePortConnectionState(
  nodeId: string,
  isTrigger: boolean,
  pendingConnection: ActiveWire | null
): NodePortConnectionState {
  return {
    isPendingTarget: Boolean(
      pendingConnection && !isTrigger && pendingConnection.sourceId !== nodeId
    ),
    isPendingOut: pendingConnection?.sourceId === nodeId && pendingConnection.sourcePort === 'out',
    isPendingTrue:
      pendingConnection?.sourceId === nodeId && pendingConnection.sourcePort === 'true',
    isPendingFalse:
      pendingConnection?.sourceId === nodeId && pendingConnection.sourcePort === 'false',
  };
}

export function createWireStartState(
  node: WorkflowNode,
  port: NodeOutputPort,
  clientX: number,
  clientY: number
): WiringState {
  const off = getOutputPortOffset(node.kind, port);
  return {
    sourceId: node.id,
    sourcePort: port,
    startClientX: clientX,
    startClientY: clientY,
    startX: node.x + off.dx,
    startY: node.y + off.dy,
    curX: node.x + off.dx,
    curY: node.y + off.dy,
    hasDragged: false,
  };
}

export function getKeyboardNudgePosition(
  node: WorkflowNode,
  key: string,
  shiftKey: boolean
): { x: number; y: number } | null {
  if (key !== 'ArrowUp' && key !== 'ArrowDown' && key !== 'ArrowLeft' && key !== 'ArrowRight') {
    return null;
  }
  const step = shiftKey ? 50 : 10;
  return {
    x: node.x + (key === 'ArrowRight' ? step : key === 'ArrowLeft' ? -step : 0),
    y: node.y + (key === 'ArrowDown' ? step : key === 'ArrowUp' ? -step : 0),
  };
}
