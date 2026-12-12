import React, { useCallback } from 'react';
import { Check, X } from 'lucide-react';
import type { WorkflowNode, WorkflowNodeRun } from '../../../types';
import { getOutputPortOffset, summarizeNodeConfig } from '../../../utils/workflowHelpers';
import { NODE_H, NODE_W, getNodeMeta, isTriggerNode } from './nodeCatalog';
import type { WiringState } from './useCanvasViewport';

export interface ActiveWire {
  sourceId: string;
  sourcePort: string;
}

export const CanvasNodeCard = React.memo(function CanvasNodeCard({
  node,
  isSelected,
  run,
  driveNameById,
  taskNameById,
  pendingConnection,
  activeWire,
  suppressNextPortClickRef,
  nodeRef,
  onSelectNode,
  onSelectEdge,
  onStartDrag,
  onMoveNode,
  onDeleteNode,
  onStartWiring,
  onClearWiring,
  onTogglePendingConnection,
  onCompleteConnection,
  announce,
}: {
  node: WorkflowNode;
  isSelected: boolean;
  run?: WorkflowNodeRun;
  driveNameById: Record<string, string>;
  taskNameById: Record<string, string>;
  pendingConnection: { sourceId: string; sourcePort: string } | null;
  activeWire: ActiveWire | null;
  suppressNextPortClickRef: React.MutableRefObject<boolean>;
  nodeRef: (id: string, el: HTMLElement | null) => void;
  onSelectNode: (id: string | null) => void;
  onSelectEdge: (id: string | null) => void;
  onStartDrag: (node: WorkflowNode, clientX: number, clientY: number) => void;
  onMoveNode: (id: string, x: number, y: number) => void;
  onDeleteNode: (id: string) => void;
  onStartWiring: (state: WiringState) => void;
  onClearWiring: () => void;
  onTogglePendingConnection: (sourceNode: WorkflowNode, sourcePort: string) => void;
  onCompleteConnection: (sourceId: string, sourcePort: string, targetNode: WorkflowNode) => boolean;
  announce: (msg: string) => void;
}) {
  const setCardRef = useCallback(
    (el: HTMLElement | null) => {
      nodeRef(node.id, el);
    },
    [nodeRef, node.id]
  );
  const meta = getNodeMeta(node.kind);
  const Icon = meta.icon;
  const isTrigger = isTriggerNode(node.kind);
  const isCond = node.kind === 'condition';

  const runRing =
    run?.status === 'success'
      ? 'ring-2 ring-emerald-500/70'
      : run?.status === 'failed'
        ? 'ring-2 ring-rose-500/80'
        : run?.status === 'skipped'
          ? 'opacity-65'
          : '';

  const isPendingTarget = Boolean(
    pendingConnection && !isTrigger && pendingConnection.sourceId !== node.id
  );
  const isPendingOut =
    pendingConnection?.sourceId === node.id && pendingConnection.sourcePort === 'out';
  const isPendingTrue =
    pendingConnection?.sourceId === node.id && pendingConnection.sourcePort === 'true';
  const isPendingFalse =
    pendingConnection?.sourceId === node.id && pendingConnection.sourcePort === 'false';

  const beginWireFromPort = (
    e: React.PointerEvent<HTMLButtonElement>,
    port: 'out' | 'true' | 'false'
  ) => {
    e.stopPropagation();
    const off = getOutputPortOffset(node.kind, port);
    onStartWiring({
      sourceId: node.id,
      sourcePort: port,
      startClientX: e.clientX,
      startClientY: e.clientY,
      startX: node.x + off.dx,
      startY: node.y + off.dy,
      curX: node.x + off.dx,
      curY: node.y + off.dy,
      hasDragged: false,
    });
  };

  const handlePortClick = (
    e: React.MouseEvent<HTMLButtonElement>,
    port: 'out' | 'true' | 'false'
  ) => {
    e.stopPropagation();
    if (suppressNextPortClickRef.current) {
      suppressNextPortClickRef.current = false;
      return;
    }
    onTogglePendingConnection(node, port);
  };

  const nodeLabel = `节点：${node.label}，${meta.label}，坐标 (${node.x}, ${node.y})`;

  return (
    <div
      role="group"
      aria-label={nodeLabel}
      style={
        {
          left: node.x,
          top: node.y,
          width: NODE_W,
          height: NODE_H,
          '--port-hit-size': 'max(24px, calc(24px / var(--canvas-zoom, 1)))',
        } as React.CSSProperties
      }
      onPointerDown={(e) => {
        e.stopPropagation();
        onSelectEdge(null);
        onSelectNode(node.id);
        onStartDrag(node, e.clientX, e.clientY);
      }}
      onPointerUp={(e) => {
        if (activeWire && !isTrigger && activeWire.sourceId !== node.id) {
          e.stopPropagation();
          onCompleteConnection(activeWire.sourceId, activeWire.sourcePort, node);
          onClearWiring();
        }
      }}
      className={`group absolute rounded-xl border bg-white dark:bg-zinc-900 shadow-sm transition-shadow cursor-move ${
        isSelected
          ? 'border-blue-500 ring-2 ring-blue-500/30 shadow-md'
          : 'border-slate-200 dark:border-zinc-700 hover:border-blue-400'
      } ${runRing}`}
    >
      <button
        ref={setCardRef}
        type="button"
        aria-pressed={isSelected}
        aria-label={nodeLabel}
        onClick={(e) => {
          e.stopPropagation();
          onSelectEdge(null);
          onSelectNode(node.id);
        }}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            e.stopPropagation();
            onSelectEdge(null);
            onSelectNode(node.id);
            announce(`已选中节点「${node.label}」`);
          } else if (
            e.key === 'ArrowUp' ||
            e.key === 'ArrowDown' ||
            e.key === 'ArrowLeft' ||
            e.key === 'ArrowRight'
          ) {
            e.preventDefault();
            e.stopPropagation();
            const step = e.shiftKey ? 50 : 10;
            const nx = node.x + (e.key === 'ArrowRight' ? step : e.key === 'ArrowLeft' ? -step : 0);
            const ny = node.y + (e.key === 'ArrowDown' ? step : e.key === 'ArrowUp' ? -step : 0);
            onMoveNode(node.id, nx, ny);
            announce(`已移动节点「${node.label}」至 (${nx}, ${ny})`);
          } else if (e.key === 'Delete' || e.key === 'Backspace') {
            e.preventDefault();
            e.stopPropagation();
            onDeleteNode(node.id);
          }
        }}
        className="absolute inset-0 z-0 rounded-xl cursor-move focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 focus-visible:ring-offset-1 dark:focus-visible:ring-offset-zinc-950"
      />
      <div
        className={`pointer-events-none absolute left-0 top-2 bottom-2 z-10 w-1 rounded-r ${meta.accent}`}
      />

      {!isTrigger && (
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
          className="absolute -left-3 top-1/2 z-10 -translate-x-1/2 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-center rounded-full cursor-pointer focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 focus-visible:ring-offset-1"
        >
          <span
            aria-hidden="true"
            className={`h-4 w-4 rounded-full border-2 border-white dark:border-zinc-900 flex items-center justify-center transition-transform ${
              (activeWire && activeWire.sourceId !== node.id) || isPendingTarget
                ? 'bg-blue-500 scale-125 ring-4 ring-blue-400/30'
                : 'bg-slate-400 dark:bg-zinc-500 group-hover:bg-blue-500'
            }`}
          />
        </button>
      )}

      <div className="pointer-events-none relative z-10 h-full flex flex-col justify-between pl-3.5 pr-4 py-2.5">
        <div className="flex items-center justify-between gap-1.5">
          <div className="flex items-center gap-1.5 min-w-0">
            <span
              className={`inline-flex h-5 w-5 shrink-0 items-center justify-center rounded-md ${meta.badgeCls}`}
            >
              <Icon className="h-3 w-3" />
            </span>
            <span className="truncate text-xs font-semibold text-slate-900 dark:text-zinc-100">
              {node.label}
            </span>
          </div>
          <div className="relative h-6 w-6 shrink-0">
            <button
              type="button"
              title="删除节点"
              aria-label={`删除节点 ${node.label}`}
              onPointerDown={(e) => e.stopPropagation()}
              onClick={(e) => {
                e.stopPropagation();
                onDeleteNode(node.id);
              }}
              style={{
                width: 'var(--port-hit-size)',
                height: 'var(--port-hit-size)',
              }}
              className={`pointer-events-auto ${
                isSelected ? 'opacity-100' : 'opacity-0 group-hover:opacity-100'
              } group-focus-within:opacity-100 focus:opacity-100 absolute right-0 top-1/2 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-end pr-1.5 rounded text-ink-muted hover:bg-rose-50 hover:text-rose-600 dark:hover:bg-rose-950/60 dark:hover:text-rose-400 focus:outline-none focus-visible:ring-2 focus-visible:ring-rose-500 transition-opacity`}
            >
              <X className="h-3 w-3 shrink-0" />
            </button>
          </div>
        </div>

        <div className="flex items-center justify-between gap-2">
          <span className="truncate text-[11px] text-ink-muted">
            {summarizeNodeConfig(node, driveNameById, taskNameById)}
          </span>
          {run && (
            <span
              title={run.summary}
              className={`pointer-events-auto inline-flex items-center gap-0.5 shrink-0 rounded px-1 py-0.5 font-mono text-[10px] font-medium ${
                run.status === 'success'
                  ? 'bg-surface-success text-ink-success'
                  : run.status === 'failed'
                    ? 'bg-surface-danger text-ink-danger'
                    : 'bg-surface-badge text-ink-badge'
              }`}
            >
              {run.status === 'success' ? (
                <>
                  <Check className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
                  <span>{run.duration_ms}ms</span>
                </>
              ) : run.status === 'failed' ? (
                <>
                  <X className="h-2.5 w-2.5 shrink-0" aria-hidden="true" />
                  <span>失败</span>
                </>
              ) : (
                '跳过'
              )}
            </span>
          )}
        </div>
      </div>

      {isCond ? (
        <>
          <button
            type="button"
            title="拖拽或点击从 True 分支连线"
            aria-label={`从 ${node.label} 的 True 分支连线`}
            aria-pressed={isPendingTrue}
            onPointerDown={(e) => beginWireFromPort(e, 'true')}
            onClick={(e) => handlePortClick(e, 'true')}
            style={{
              width: 'var(--port-hit-size)',
              height: 'var(--port-hit-size)',
              right: 'auto',
              left: 'calc(100% - 12px)',
              top: 'min(30%, calc(50% - 1px - var(--port-hit-size) / 2))',
            }}
            className="group/port absolute -right-3 z-10 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-start pl-0.5 rounded-full cursor-crosshair focus:outline-none focus-visible:ring-2 focus-visible:ring-emerald-500 focus-visible:ring-offset-1"
          >
            <span
              aria-hidden="true"
              style={{ top: 'max(0px, calc(var(--port-hit-size) / 2 - 14.2px))' }}
              className={`relative h-5 w-5 shrink-0 rounded-full border-2 border-white dark:border-zinc-900 bg-surface-success-solid text-[9px] font-bold text-white flex items-center justify-center group-hover/port:scale-125 transition-transform ${
                isPendingTrue ? 'scale-125 ring-4 ring-emerald-400/50 animate-pulse' : ''
              }`}
            >
              T
            </span>
          </button>
          <button
            type="button"
            title="拖拽或点击从 False 分支连线"
            aria-label={`从 ${node.label} 的 False 分支连线`}
            aria-pressed={isPendingFalse}
            onPointerDown={(e) => beginWireFromPort(e, 'false')}
            onClick={(e) => handlePortClick(e, 'false')}
            style={{
              width: 'var(--port-hit-size)',
              height: 'var(--port-hit-size)',
              right: 'auto',
              left: 'calc(100% - 12px)',
              top: 'max(72%, calc(50% + 1px + var(--port-hit-size) / 2))',
            }}
            className="group/port absolute -right-3 z-10 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-start pl-0.5 rounded-full cursor-crosshair focus:outline-none focus-visible:ring-2 focus-visible:ring-amber-500 focus-visible:ring-offset-1"
          >
            <span
              aria-hidden="true"
              style={{ top: 'min(0px, calc(15.72px - var(--port-hit-size) / 2))' }}
              className={`relative h-5 w-5 shrink-0 rounded-full border-2 border-white dark:border-zinc-900 bg-surface-warning-solid text-[9px] font-bold text-white flex items-center justify-center group-hover/port:scale-125 transition-transform ${
                isPendingFalse ? 'scale-125 ring-4 ring-amber-400/50 animate-pulse' : ''
              }`}
            >
              F
            </span>
          </button>
        </>
      ) : (
        <button
          type="button"
          title="拖拽或点击输出端口连线"
          aria-label={`从 ${node.label} 输出端口连线`}
          aria-pressed={isPendingOut}
          onPointerDown={(e) => beginWireFromPort(e, 'out')}
          onClick={(e) => handlePortClick(e, 'out')}
          style={{
            width: 'var(--port-hit-size)',
            height: 'var(--port-hit-size)',
            right: 'auto',
            left: 'calc(100% - 12px)',
          }}
          className="group/port absolute -right-3 top-1/2 z-10 -translate-y-1/2 h-6 w-6 min-h-6 min-w-6 inline-flex items-center justify-start pl-1 rounded-full cursor-crosshair focus:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 focus-visible:ring-offset-1"
        >
          <span
            aria-hidden="true"
            className={`h-4 w-4 shrink-0 rounded-full border-2 border-white dark:border-zinc-900 bg-blue-600 group-hover/port:scale-125 transition-transform ${
              isPendingOut ? 'scale-125 ring-4 ring-blue-400/50 animate-pulse' : ''
            }`}
          />
        </button>
      )}
    </div>
  );
});
