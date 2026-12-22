import { useInert } from '../../hooks/useInert';
import type { WorkflowDefinition, WorkflowNodeRun } from '../../types/workflows';
import { WorkflowCanvas } from '../WorkflowCanvas';
import { WorkflowEditorToolbar } from './WorkflowEditorToolbar';
import { WorkflowInspector } from './WorkflowInspector';
import { WorkflowStudioProvider } from './WorkflowStudioProvider';
import type { WorkflowStudioContextValue } from './workflowStudioContext';

interface WorkflowWorkspaceStageProps {
  draft: WorkflowDefinition;
  studioContextValue: WorkflowStudioContextValue;
  selectedNodeId: string | null;
  selectedEdgeId: string | null;
  nodeRunMap: Record<string, WorkflowNodeRun>;
  driveNameById: Record<string, string>;
  taskNameById: Record<string, string>;
  rightCollapsed: boolean;
  onSelectNode: (id: string | null) => void;
  onSelectEdge: (id: string | null) => void;
  onMoveNode: (id: string, x: number, y: number, recordHistory?: boolean) => void;
  onConnect: (source: string, sourcePort: string, target: string) => void;
  onDeleteNode: (id: string) => void;
  onDeleteEdge: (id: string) => void;
  onAutoLayout: () => void;
}

export function WorkflowWorkspaceStage({
  draft,
  studioContextValue,
  selectedNodeId,
  selectedEdgeId,
  nodeRunMap,
  driveNameById,
  taskNameById,
  rightCollapsed,
  onSelectNode,
  onSelectEdge,
  onMoveNode,
  onConnect,
  onDeleteNode,
  onDeleteEdge,
  onAutoLayout,
}: WorkflowWorkspaceStageProps) {
  const rightSidebarRef = useInert(rightCollapsed);

  return (
    <WorkflowStudioProvider value={studioContextValue}>
      <div className="flex-1 min-w-0 flex flex-col rounded-xl border border-border-subtle surface-card">
        <WorkflowEditorToolbar />

        <div className="flex-1 min-h-0 flex flex-col xl:flex-row xl:overflow-hidden rounded-b-xl">
          <div className="h-[380px] sm:h-[420px] xl:h-auto xl:flex-1 xl:min-h-0 relative overflow-hidden">
            <WorkflowCanvas
              key={draft.id}
              nodes={draft.nodes}
              edges={draft.edges}
              selectedNodeId={selectedNodeId}
              selectedEdgeId={selectedEdgeId}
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
          </div>

          <div
            ref={rightSidebarRef}
            data-testid="workflow-right-sidebar"
            data-state={rightCollapsed ? 'closed' : 'open'}
            aria-hidden={rightCollapsed || undefined}
            className={`flex flex-col xl:shrink-0 xl:min-h-0 xl:overflow-hidden transition-[width,opacity] duration-[220ms] ease-[var(--ease-out-expo)] ${
              rightCollapsed
                ? 'h-0 overflow-hidden xl:h-auto xl:w-0 opacity-0 pointer-events-none'
                : 'w-full xl:w-80 opacity-100'
            }`}
          >
            <WorkflowInspector />
          </div>
        </div>
      </div>
    </WorkflowStudioProvider>
  );
}
