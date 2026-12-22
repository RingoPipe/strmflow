import { useCallback, useMemo, useRef, useState } from 'react';
import { useInert } from '../../hooks/useInert';
import { copyToClipboard } from '../../utils/clipboard';
import { PageHeader, Skeleton, SkeletonListRows } from '../UiPrimitives';
import { WorkflowCanvas } from '../WorkflowCanvas';
import type { WorkflowRightMode, WorkflowsPanelProps } from './types';
import { useWorkflowGraphActions } from './useWorkflowGraphActions';
import { useWorkflowShortcuts } from './useWorkflowShortcuts';
import { useWorkflowsPersistence } from './useWorkflowsPersistence';
import { WorkflowEditorToolbar } from './WorkflowEditorToolbar';
import { WorkflowEmptyState } from './WorkflowEmptyState';
import { WorkflowInspector } from './WorkflowInspector';
import { WorkflowListSidebar } from './WorkflowListSidebar';
import { buildWebhookTriggerUrl } from './workflowEditorHelpers';

function WorkflowWorkspaceSkeleton() {
  return (
    <div
      role="status"
      aria-busy="true"
      aria-label="加载工作流"
      className="flex-1 min-w-0 flex flex-col rounded-xl border border-slate-200 dark:border-zinc-800 surface-card overflow-hidden"
    >
      <div
        aria-hidden="true"
        className="px-4 py-2.5 border-b border-slate-200 dark:border-zinc-800 flex flex-wrap items-center justify-between gap-3"
      >
        <div className="flex items-center gap-3 min-w-0">
          <Skeleton className="h-6 w-32 sm:w-44 rounded-full" />
          <Skeleton className="h-5 w-16 rounded-full shrink-0" />
        </div>
        <div className="flex items-center gap-2 shrink-0">
          <Skeleton className="h-7 w-20 rounded-lg" />
          <Skeleton className="h-7 w-20 rounded-lg" />
          <Skeleton className="h-7 w-7 rounded-lg" />
        </div>
      </div>

      <div
        aria-hidden="true"
        className="flex-1 min-h-0 flex flex-col xl:flex-row xl:overflow-hidden rounded-b-xl"
      >
        <div
          className="h-[380px] sm:h-[420px] xl:h-auto xl:flex-1 xl:min-h-0 relative flex items-center justify-center p-6 overflow-hidden sf-workflow-canvas"
          style={{
            backgroundImage: 'radial-gradient(rgba(16, 185, 129, 0.22) 1.05px, transparent 1.05px)',
            backgroundSize: '20px 20px',
          }}
        >
          <div className="relative flex flex-wrap md:flex-nowrap items-center justify-center md:justify-between gap-4 w-full max-w-2xl">
            <svg
              className="hidden md:block absolute inset-0 w-full h-full pointer-events-none"
              fill="none"
              preserveAspectRatio="none"
              viewBox="0 0 672 160"
            >
              <path
                d="M 184 80 C 208 80, 220 80, 244 80"
                stroke="currentColor"
                className="text-slate-300 dark:text-zinc-700"
                strokeDasharray="6 6"
                strokeLinecap="round"
                strokeWidth="2"
              />
              <path
                d="M 428 80 C 452 80, 464 80, 488 80"
                stroke="currentColor"
                className="text-slate-300 dark:text-zinc-700"
                strokeDasharray="6 6"
                strokeLinecap="round"
                strokeWidth="2"
              />
            </svg>
            {[0, 1, 2].map((idx) => (
              <div
                key={idx}
                className="relative z-10 w-44 rounded-xl border border-slate-200/80 dark:border-zinc-800 surface-card p-3.5 space-y-3"
              >
                <div className="flex items-center gap-2.5">
                  <Skeleton className="h-7 w-7 rounded-lg shrink-0" />
                  <Skeleton className="h-3.5 w-24" />
                </div>
                <div className="space-y-2">
                  <Skeleton className="h-2.5 w-full" />
                  <Skeleton className="h-2.5 w-4/5" />
                </div>
                <div className="pt-1.5 border-t border-slate-100 dark:border-zinc-800 flex items-center justify-between">
                  <Skeleton className="h-4 w-12 rounded-full" />
                  <Skeleton className="h-2 w-2 rounded-full" />
                </div>
              </div>
            ))}
          </div>
        </div>

        <div className="w-full xl:w-80 xl:shrink-0 xl:min-h-0 border-t xl:border-t-0 xl:border-l border-slate-200 dark:border-zinc-800 bg-surface-sidebar flex flex-col">
          <div className="px-3 py-2.5 border-b border-slate-200 dark:border-zinc-800 flex items-center justify-between">
            <div className="flex items-center gap-2">
              <Skeleton className="h-5 w-16 rounded" />
              <Skeleton className="h-5 w-20 rounded" />
            </div>
            <Skeleton className="h-6 w-6 rounded" />
          </div>
          <div className="p-3.5 flex-1">
            <SkeletonListRows
              rows={4}
              variant="card"
              withAvatar
              avatarClassName="h-5 w-5 rounded-full shrink-0"
              label="加载检查器..."
            />
          </div>
        </div>
      </div>
    </div>
  );
}

export function WorkflowsPanel({
  config,
  drives,
  tasks,
  onTriggerJobPoll,
  notify,
}: WorkflowsPanelProps) {
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [selectedEdgeId, setSelectedEdgeId] = useState<string | null>(null);
  const [showTemplates, setShowTemplates] = useState(false);
  const [rightMode, setRightMode] = useState<WorkflowRightMode>('inspector');
  const [leftCollapsed, setLeftCollapsed] = useState(false);
  const [rightCollapsed, setRightCollapsed] = useState(false);
  const leftSidebarRef = useRef<HTMLDivElement | null>(null);
  const rightSidebarRef = useRef<HTMLDivElement | null>(null);

  useInert(leftSidebarRef, leftCollapsed);
  useInert(rightSidebarRef, rightCollapsed);

  const handleResetSelection = useCallback(() => {
    setSelectedNodeId(null);
    setSelectedEdgeId(null);
  }, []);

  const handleWorkflowCreated = useCallback(() => {
    setShowTemplates(false);
  }, []);

  const handleShowRuns = useCallback(() => {
    setRightMode('runs');
  }, []);

  const {
    workflows,
    loadingWorkflows,
    activeId,
    draft,
    dirty,
    canUndo,
    canRedo,
    saving,
    running,
    rotatingToken,
    revealedTokens,
    runs,
    loadingRuns,
    activeRun,
    nodeRunMap,
    setActiveRunId,
    commitHistory,
    undo,
    redo,
    loadRuns,
    selectWorkflow,
    createNewWorkflow,
    saveDraft,
    runCurrentWorkflow,
    rotateWebhookToken,
    deleteCurrentWorkflow,
  } = useWorkflowsPersistence({
    onTriggerJobPoll,
    notify,
    onResetSelection: handleResetSelection,
    onWorkflowCreated: handleWorkflowCreated,
    onShowRuns: handleShowRuns,
  });

  useWorkflowShortcuts(undo, redo);

  const {
    addNodeToDraft,
    updateSelectedNode,
    updateSelectedNodeConfig,
    moveNode,
    connectNodes,
    deleteNodeById,
    deleteEdgeById,
    handleAutoLayout,
  } = useWorkflowGraphActions({
    draft,
    drives,
    tasks,
    selectedNodeId,
    selectedEdgeId,
    setSelectedNodeId,
    setSelectedEdgeId,
    setRightMode,
    commitHistory,
  });

  const driveNameById = useMemo(
    () => Object.fromEntries(drives.map((d) => [d.drive_id, d.drive_name])),
    [drives]
  );
  const taskNameById = useMemo(() => Object.fromEntries(tasks.map((t) => [t.id, t.name])), [tasks]);

  const selectedNode = draft?.nodes.find((n) => n.id === selectedNodeId) || null;
  const visibleWebhookToken = draft ? revealedTokens[draft.id] || draft.webhook_token || '' : '';
  const webhookUrl = draft
    ? buildWebhookTriggerUrl(
        config.server.public_url,
        window.location.origin,
        draft.id,
        visibleWebhookToken
      )
    : '';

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
            onToggleTemplates={() => setShowTemplates((v) => !v)}
            onSelectWorkflow={selectWorkflow}
            onCreateWorkflow={createNewWorkflow}
          />
        </div>

        {!draft ? (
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
          <div className="flex-1 min-w-0 flex flex-col rounded-xl border border-border-subtle surface-card">
            <WorkflowEditorToolbar
              draft={draft}
              dirty={dirty}
              saving={saving}
              running={running}
              canUndo={canUndo}
              canRedo={canRedo}
              leftCollapsed={leftCollapsed}
              rightCollapsed={rightCollapsed}
              onToggleLeft={() => setLeftCollapsed((v) => !v)}
              onToggleRight={() => setRightCollapsed((v) => !v)}
              onNameChange={(name) =>
                commitHistory((prev) => ({ ...prev, name }), { coalesceKey: 'workflow:name' })
              }
              onEnabledChange={(enabled) => commitHistory((prev) => ({ ...prev, enabled }))}
              onUndo={undo}
              onRedo={redo}
              onAddNode={addNodeToDraft}
              onSave={saveDraft}
              onRun={runCurrentWorkflow}
              onDeleteWorkflow={deleteCurrentWorkflow}
            />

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
                  onSelectNode={(id) => {
                    setSelectedNodeId(id);
                    if (id) setRightMode('inspector');
                  }}
                  onSelectEdge={setSelectedEdgeId}
                  onMoveNode={moveNode}
                  onConnect={connectNodes}
                  onDeleteNode={deleteNodeById}
                  onDeleteEdge={deleteEdgeById}
                  onAutoLayout={handleAutoLayout}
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
                <WorkflowInspector
                  draft={draft}
                  selectedNode={selectedNode}
                  rightMode={rightMode}
                  runs={runs}
                  loadingRuns={loadingRuns}
                  activeRun={activeRun}
                  config={config}
                  drives={drives}
                  tasks={tasks}
                  webhookUrl={webhookUrl}
                  visibleWebhookToken={visibleWebhookToken}
                  rotatingToken={rotatingToken}
                  onSetRightMode={setRightMode}
                  onRefreshRuns={() => void loadRuns(draft.id)}
                  onSelectRun={setActiveRunId}
                  onSelectNode={(id) => setSelectedNodeId(id)}
                  onDescriptionChange={(description) =>
                    commitHistory((prev) => ({ ...prev, description }), {
                      coalesceKey: 'workflow:description',
                    })
                  }
                  onCopyWebhook={(msg) => {
                    void copyToClipboard(webhookUrl).then((ok) => {
                      if (ok) {
                        notify('success', msg);
                      } else {
                        notify('error', '复制 Webhook 地址失败，请手动复制');
                      }
                    });
                  }}
                  onRotateWebhookToken={rotateWebhookToken}
                  onUpdateSelectedNode={updateSelectedNode}
                  onUpdateSelectedNodeConfig={updateSelectedNodeConfig}
                  onConnectNodes={connectNodes}
                  onDeleteNode={deleteNodeById}
                  onDeleteEdge={deleteEdgeById}
                />
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
