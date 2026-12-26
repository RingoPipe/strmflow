import React, { useCallback } from 'react';
import type { WorkflowNode, WorkflowNodeRun } from '../../../types/workflows';
import { summarizeNodeConfig } from '../../../utils/workflowHelpers';
import { NODE_H, NODE_W, getNodeMeta, isTriggerNode } from './nodeCatalog';
import { CanvasNodeCardBody } from './node-card/CanvasNodeCardBody';
import { CanvasNodeInputPort, CanvasNodeOutputPorts } from './node-card/CanvasNodePorts';
import {
  NODE_PORT_HIT_SIZE,
  createWireStartState,
  getKeyboardNudgePosition,
  getNodeCardAriaLabel,
  getNodeCardClassName,
  getNodePortConnectionState,
  type NodeOutputPort,
} from './node-card/nodeCardHelpers';
import { useWorkflowCanvasContext, type ActiveWire } from './workflowCanvasContext';

export type { ActiveWire };

export const CanvasNodeCard = React.memo(function CanvasNodeCard({
  node,
  isSelected,
  run,
}: {
  node: WorkflowNode;
  isSelected: boolean;
  run?: WorkflowNodeRun;
}) {
  const {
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
  } = useWorkflowCanvasContext();

  const setCardRef = useCallback(
    (el: HTMLElement | null) => {
      nodeRef(node.id, el);
    },
    [nodeRef, node.id]
  );

  const meta = getNodeMeta(node.kind);
  const isTrigger = isTriggerNode(node.kind);
  const isCond = node.kind === 'condition';
  const connectionState = getNodePortConnectionState(node.id, isTrigger, pendingConnection);
  const nodeLabel = getNodeCardAriaLabel(node, meta.label);
  const configSummary = summarizeNodeConfig(node, driveNameById, taskNameById);

  const beginWireFromPort = (e: React.PointerEvent<HTMLButtonElement>, port: NodeOutputPort) => {
    if (typeof e.button === 'number' && e.button !== 0) return;
    e.stopPropagation();
    onStartWiring(createWireStartState(node, port, e.clientX, e.clientY));
  };

  const handlePortClick = (e: React.MouseEvent<HTMLButtonElement>, port: NodeOutputPort) => {
    e.stopPropagation();
    if (suppressNextPortClickRef.current) {
      suppressNextPortClickRef.current = false;
      return;
    }
    onTogglePendingConnection(node, port);
  };

  const handleCardKeyDown = (e: React.KeyboardEvent<HTMLButtonElement>) => {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      e.stopPropagation();
      onSelectEdge(null);
      onSelectNode(node.id);
      announce(`已选中节点「${node.label}」`);
      return;
    }
    const nudged = getKeyboardNudgePosition(node, e.key, e.shiftKey);
    if (nudged) {
      e.preventDefault();
      e.stopPropagation();
      onMoveNode(node.id, nudged.x, nudged.y);
      announce(`已移动节点「${node.label}」至 (${nudged.x}, ${nudged.y})`);
      return;
    }
    if (e.key === 'Delete' || e.key === 'Backspace') {
      e.preventDefault();
      e.stopPropagation();
      onDeleteNode(node.id);
    }
  };

  const cardStyle: React.CSSProperties & { '--port-hit-size': string } = {
    left: node.x,
    top: node.y,
    width: NODE_W,
    height: NODE_H,
    '--port-hit-size': NODE_PORT_HIT_SIZE,
  };

  return (
    <div
      role="group"
      aria-label={nodeLabel}
      style={cardStyle}
      onPointerDown={(e) => {
        if (typeof e.button === 'number' && e.button !== 0) return;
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
      className={getNodeCardClassName(isSelected, run)}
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
        onKeyDown={handleCardKeyDown}
        className="absolute inset-0 z-0 rounded-xl cursor-move"
      />
      <div
        className={`pointer-events-none absolute left-0 top-2.5 bottom-2.5 z-10 w-[2px] rounded-r ${meta.accent}`}
      />

      {!isTrigger && (
        <CanvasNodeInputPort
          node={node}
          activeWire={activeWire}
          pendingConnection={pendingConnection}
          isPendingTarget={connectionState.isPendingTarget}
          onCompleteConnection={onCompleteConnection}
          onClearWiring={onClearWiring}
        />
      )}

      <CanvasNodeCardBody
        node={node}
        icon={meta.icon}
        badgeCls={meta.badgeCls}
        configSummary={configSummary}
        isSelected={isSelected}
        run={run}
        onDeleteNode={onDeleteNode}
      />

      <CanvasNodeOutputPorts
        nodeLabel={node.label}
        isCondition={isCond}
        connectionState={connectionState}
        onBeginWire={beginWireFromPort}
        onPortClick={handlePortClick}
      />
    </div>
  );
});
