import { createContext, useContext } from 'react';
import type React from 'react';
import type { WorkflowNode } from '../../../types/workflows';
import type { WiringState } from './useCanvasViewport';

export interface ActiveWire {
  sourceId: string;
  sourcePort: string;
}

export interface WorkflowCanvasContextValue {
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
}

export const WorkflowCanvasContext = createContext<WorkflowCanvasContextValue | null>(null);

export function useWorkflowCanvasContext(): WorkflowCanvasContextValue {
  const ctx = useContext(WorkflowCanvasContext);
  if (!ctx) {
    throw new Error('useWorkflowCanvasContext must be used within WorkflowCanvasProvider');
  }
  return ctx;
}
