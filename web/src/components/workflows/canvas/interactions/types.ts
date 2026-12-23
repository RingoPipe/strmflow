import type { MutableRefObject } from 'react';
import type { WorkflowEdge, WorkflowNode } from '../../../../types/workflows';
import type { WiringState } from '../canvasViewportGeometry';

export interface UseWorkflowCanvasInteractionsOptions {
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
  displayNodes: WorkflowNode[];
  wiring: WiringState | null;
  containerRef: MutableRefObject<HTMLDivElement | null>;
  suppressNextPortClickRef: MutableRefObject<boolean>;
  driveNameById: Record<string, string>;
  taskNameById: Record<string, string>;
  onSelectNode: (id: string | null) => void;
  onSelectEdge: (id: string | null) => void;
  onMoveNode: (id: string, x: number, y: number) => void;
  onConnect: (source: string, sourcePort: string, target: string) => void;
  onDeleteNode: (id: string) => void;
  onDeleteEdge: (id: string) => void;
  onAutoLayout: () => void;
  setWiring: (next: WiringState | null) => void;
  startNodeDrag: (node: WorkflowNode, clientX: number, clientY: number) => void;
  startPan: (clientX: number, clientY: number) => void;
  panBy: (dx: number, dy: number, directionLabel: string) => void;
  zoomBy: (delta: number) => void;
  fitView: () => void;
  scheduleFitViewAfterLayout: () => void;
  announce: (msg: string) => void;
}
