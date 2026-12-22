import { useInert } from '../../hooks/useInert';
import { PageHeader } from '../ui/PageHeader';
import { useWorkflowStudioController } from './useWorkflowStudioController';
import { WorkflowEmptyState } from './WorkflowEmptyState';
import { WorkflowListSidebar } from './WorkflowListSidebar';
import { WorkflowWorkspaceSkeleton } from './WorkflowWorkspaceSkeleton';
import { WorkflowWorkspaceStage } from './WorkflowWorkspaceStage';

export function WorkflowsPanel() {
  const {
    drives,
    tasks,
    workflows,
    loadingWorkflows,
    activeId,
    draft,
    showTemplates,
    leftCollapsed,
    rightCollapsed,
    selectedNodeId,
    selectedEdgeId,
    nodeRunMap,
    driveNameById,
    taskNameById,
    studioContextValue,
    handleToggleTemplates,
    handleSelectNodeFromCanvas,
    setSelectedEdgeId,
    selectWorkflow,
    createNewWorkflow,
    moveNode,
    connectNodes,
    deleteNodeById,
    deleteEdgeById,
    handleAutoLayout,
  } = useWorkflowStudioController();

  const leftSidebarRef = useInert(leftCollapsed);

  return (
    <div className="flex flex-col gap-4 h-auto xl:h-full xl:min-h-[600px]">
      <PageHeader
        title="工作流编排"
        description="以事件、定时与 Webhook 驱动的可视化同步与联动流水线"
      />
      <div className="flex-1 min-h-0 flex flex-col lg:flex-row">
        <div
          ref={leftSidebarRef}
          data-testid="workflow-left-sidebar"
          data-state={leftCollapsed ? 'closed' : 'open'}
          aria-hidden={leftCollapsed || undefined}
          className={`shrink-0 overflow-hidden flex flex-col transition-[width,opacity,margin] duration-[220ms] ease-[var(--ease-out-expo)] ${
            leftCollapsed
              ? 'h-0 mb-0 lg:h-auto lg:mr-0 lg:w-0 opacity-0 pointer-events-none'
              : 'w-full mb-4 lg:mb-0 lg:mr-4 lg:w-64 opacity-100'
          }`}
        >
          <WorkflowListSidebar
            workflows={workflows}
            activeId={activeId}
            loading={loadingWorkflows}
            showTemplates={showTemplates}
            drives={drives}
            tasks={tasks}
            onToggleTemplates={handleToggleTemplates}
            onSelectWorkflow={selectWorkflow}
            onCreateWorkflow={createNewWorkflow}
          />
        </div>

        {!draft || !studioContextValue ? (
          loadingWorkflows ? (
            <WorkflowWorkspaceSkeleton />
          ) : (
            <WorkflowEmptyState
              drives={drives}
              tasks={tasks}
              onCreateWorkflow={createNewWorkflow}
            />
          )
        ) : (
          <WorkflowWorkspaceStage
            draft={draft}
            studioContextValue={studioContextValue}
            selectedNodeId={selectedNodeId}
            selectedEdgeId={selectedEdgeId}
            nodeRunMap={nodeRunMap}
            driveNameById={driveNameById}
            taskNameById={taskNameById}
            rightCollapsed={rightCollapsed}
            onSelectNode={handleSelectNodeFromCanvas}
            onSelectEdge={setSelectedEdgeId}
            onMoveNode={moveNode}
            onConnect={connectNodes}
            onDeleteNode={deleteNodeById}
            onDeleteEdge={deleteEdgeById}
            onAutoLayout={handleAutoLayout}
          />
        )}
      </div>
    </div>
  );
}
