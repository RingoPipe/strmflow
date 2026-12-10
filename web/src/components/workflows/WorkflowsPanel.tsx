import { useCallback, useMemo, useState } from 'react';
import { copyToClipboard } from '../../utils/clipboard';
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
    <div className="flex flex-col lg:flex-row gap-4 h-auto xl:h-full xl:min-h-[600px]">
      <WorkflowListSidebar
        workflows={workflows}
        activeId={activeId}
        showTemplates={showTemplates}
        drives={drives}
        tasks={tasks}
        onToggleTemplates={() => setShowTemplates((v) => !v)}
        onSelectWorkflow={selectWorkflow}
        onCreateWorkflow={createNewWorkflow}
      />

      {!draft ? (
        <WorkflowEmptyState drives={drives} tasks={tasks} onCreateWorkflow={createNewWorkflow} />
      ) : (
        <div className="flex-1 min-w-0 flex flex-col rounded-xl border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900">
          <WorkflowEditorToolbar
            draft={draft}
            dirty={dirty}
            saving={saving}
            running={running}
            canUndo={canUndo}
            canRedo={canRedo}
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
            <div className="h-[380px] sm:h-[420px] xl:h-auto xl:flex-1 xl:min-h-0 relative">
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

            <WorkflowInspector
              draft={draft}
              selectedNode={selectedNode}
              rightMode={rightMode}
              runs={runs}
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
      )}
    </div>
  );
}
