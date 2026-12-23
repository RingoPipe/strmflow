import type React from 'react';
import type { WorkflowNode } from '../../../../types/workflows';
import type { ActiveWire } from '../workflowCanvasContext';
import type { NodeOutputPort, NodePortConnectionState } from './nodeCardHelpers';

interface CanvasNodeInputPortProps {
  node: WorkflowNode;
  activeWire: ActiveWire | null;
  pendingConnection: ActiveWire | null;
  isPendingTarget: boolean;
  onCompleteConnection: (sourceId: string, sourcePort: string, targetNode: WorkflowNode) => boolean;
  onClearWiring: () => void;
}

export function CanvasNodeInputPort({
  node,
  activeWire,
  pendingConnection,
  isPendingTarget,
  onCompleteConnection,
  onClearWiring,
}: CanvasNodeInputPortProps) {
  const isHighlighted = (activeWire && activeWire.sourceId !== node.id) || isPendingTarget;

  return (
    <button
      type="button"
      title={isPendingTarget ? '点击完成连线到此节点' : '拖入连线到此节点'}
      aria-label={`连接到 ${node.label} 输入端口`}
      onPointerDown={(e) => e.stopPropagation()}
      onPointerUp={(e) => {
        if (activeWire && activeWire.sourceId !== node.id) {
          e.stopPropagation();
          onCompleteConnection(activeWire.sourceId, activeWire.sourcePort, node);
          onClearWiring();
        }
      }}
      onClick={(e) => {
        e.stopPropagation();
        if (pendingConnection) {
          onCompleteConnection(pendingConnection.sourceId, pendingConnection.sourcePort, node);
        }
      }}
      style={{
        left: 0,
        width: 'var(--port-hit-size)',
        height: 'var(--port-hit-size)',
      }}
      className="absolute -left-3 top-1/2 z-10 -translate-x-1/2 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-center rounded-full cursor-pointer"
    >
      <span
        aria-hidden="true"
        className={`h-4 w-4 rounded-full border-2 border-surface-card flex items-center justify-center transition-transform ${
          isHighlighted
            ? 'bg-indicator-good scale-125 ring-4 ring-indicator-good/25'
            : 'bg-indicator-neutral group-hover:bg-indicator-good'
        }`}
      />
    </button>
  );
}

interface CanvasNodeOutputPortsProps {
  nodeLabel: string;
  isCondition: boolean;
  connectionState: NodePortConnectionState;
  onBeginWire: (e: React.PointerEvent<HTMLButtonElement>, port: NodeOutputPort) => void;
  onPortClick: (e: React.MouseEvent<HTMLButtonElement>, port: NodeOutputPort) => void;
}

export function CanvasNodeOutputPorts({
  nodeLabel,
  isCondition,
  connectionState,
  onBeginWire,
  onPortClick,
}: CanvasNodeOutputPortsProps) {
  const { isPendingOut, isPendingTrue, isPendingFalse } = connectionState;

  if (isCondition) {
    return (
      <>
        <button
          type="button"
          title="拖拽或点击从 True 分支连线"
          aria-label={`从 ${nodeLabel} 的 True 分支连线`}
          aria-pressed={isPendingTrue}
          onPointerDown={(e) => onBeginWire(e, 'true')}
          onClick={(e) => onPortClick(e, 'true')}
          style={{
            width: 'var(--port-hit-size)',
            height: 'var(--port-hit-size)',
            right: 'auto',
            left: 'calc(100% - 12px)',
            top: 'min(30%, calc(50% - 1px - var(--port-hit-size) / 2))',
          }}
          className="group/port absolute -right-3 z-10 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-start pl-0.5 rounded-full cursor-crosshair"
        >
          <span
            aria-hidden="true"
            style={{ top: 'max(0px, calc(var(--port-hit-size) / 2 - 14.2px))' }}
            className={`relative h-5 w-5 shrink-0 rounded-full border-2 border-surface-card bg-surface-success-solid text-[9px] font-bold text-white flex items-center justify-center group-hover/port:scale-125 transition-transform ${
              isPendingTrue ? 'scale-125 ring-4 ring-emerald-400/50 animate-pulse' : ''
            }`}
          >
            T
          </span>
        </button>
        <button
          type="button"
          title="拖拽或点击从 False 分支连线"
          aria-label={`从 ${nodeLabel} 的 False 分支连线`}
          aria-pressed={isPendingFalse}
          onPointerDown={(e) => onBeginWire(e, 'false')}
          onClick={(e) => onPortClick(e, 'false')}
          style={{
            width: 'var(--port-hit-size)',
            height: 'var(--port-hit-size)',
            right: 'auto',
            left: 'calc(100% - 12px)',
            top: 'max(72%, calc(50% + 1px + var(--port-hit-size) / 2))',
          }}
          className="group/port absolute -right-3 z-10 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-start pl-0.5 rounded-full cursor-crosshair"
        >
          <span
            aria-hidden="true"
            style={{ top: 'min(0px, calc(15.72px - var(--port-hit-size) / 2))' }}
            className={`relative h-5 w-5 shrink-0 rounded-full border-2 border-surface-card bg-surface-warning-solid text-[9px] font-bold text-white flex items-center justify-center group-hover/port:scale-125 transition-transform ${
              isPendingFalse ? 'scale-125 ring-4 ring-amber-400/50 animate-pulse' : ''
            }`}
          >
            F
          </span>
        </button>
      </>
    );
  }

  return (
    <button
      type="button"
      title="拖拽或点击输出端口连线"
      aria-label={`从 ${nodeLabel} 输出端口连线`}
      aria-pressed={isPendingOut}
      onPointerDown={(e) => onBeginWire(e, 'out')}
      onClick={(e) => onPortClick(e, 'out')}
      style={{
        width: 'var(--port-hit-size)',
        height: 'var(--port-hit-size)',
        right: 'auto',
        left: 'calc(100% - 12px)',
      }}
      className="group/port absolute -right-3 top-1/2 z-10 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-start pl-1 rounded-full cursor-crosshair"
    >
      <span
        aria-hidden="true"
        className={`h-4 w-4 shrink-0 rounded-full border-2 border-surface-card bg-surface-accent group-hover/port:scale-125 transition-transform ${
          isPendingOut ? 'scale-125 ring-4 ring-emerald-500/30 animate-pulse' : ''
        }`}
      />
    </button>
  );
}
