import { useCallback, useMemo, useState } from 'react';
import { useAppConfig, useDrives, useTasks } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import { copyToClipboard } from '../../utils/clipboard';
import type { WorkflowRightMode } from './types';
import { useWorkflowGraphActions } from './useWorkflowGraphActions';
import { useWorkflowShortcuts } from './useWorkflowShortcuts';
import { useWorkflowsPersistence } from './useWorkflowsPersistence';
import { buildWebhookTriggerUrl } from './workflowEditorHelpers';
import type { WorkflowStudioContextValue } from './workflowStudioContext';

export function useWorkflowStudioController() {
  const config = useAppConfig();
  const drives = useDrives();
  const tasks = useTasks();
  const [selectedNodeId, setSelectedNodeId] = useState<string | null>(null);
  const [selectedEdgeId, setSelectedEdgeId] = useState<string | null>(null);
  const [showTemplates, setShowTemplates] = useState(false);
  const [rightMode, setRightMode] = useState<WorkflowRightMode>('inspector');
  const [leftCollapsed, setLeftCollapsed] = useState(false);
  const [rightCollapsed, setRightCollapsed] = useState(false);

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

  const handleToggleTemplates = useCallback(() => {
    setShowTemplates((v) => !v);
  }, []);

  const handleSelectNodeFromCanvas = useCallback((id: string | null) => {
    setSelectedNodeId(id);
    if (id) setRightMode('inspector');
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
  const webhookUrl =
    draft && config
      ? buildWebhookTriggerUrl(
          config.server.public_url,
          window.location.origin,
          draft.id,
          visibleWebhookToken
        )
      : '';

  const studioContextValue = useMemo<WorkflowStudioContextValue | null>(() => {
    if (!draft || !config) return null;
    return {
      draft,
      dirty,
      saving,
      running,
      canUndo,
      canRedo,
      leftCollapsed,
      rightCollapsed,
      onToggleLeft: () => setLeftCollapsed((v) => !v),
      onToggleRight: () => setRightCollapsed((v) => !v),
      onNameChange: (name: string) =>
        commitHistory((prev) => ({ ...prev, name }), { coalesceKey: 'workflow:name' }),
      onEnabledChange: (enabled: boolean) => commitHistory((prev) => ({ ...prev, enabled })),
      onUndo: undo,
      onRedo: redo,
      onAddNode: addNodeToDraft,
      onSave: saveDraft,
      onRun: runCurrentWorkflow,
      onDeleteWorkflow: deleteCurrentWorkflow,
      selectedNode,
      rightMode,
      runs,
      loadingRuns,
      activeRun,
      config,
      drives,
      tasks,
      webhookUrl,
      visibleWebhookToken,
      rotatingToken,
      onSetRightMode: setRightMode,
      onRefreshRuns: () => void loadRuns(draft.id),
      onSelectRun: setActiveRunId,
      onSelectNode: (id: string) => setSelectedNodeId(id),
      onDescriptionChange: (description: string) =>
        commitHistory((prev) => ({ ...prev, description }), {
          coalesceKey: 'workflow:description',
        }),
      onCopyWebhook: (msg: string) => {
        void copyToClipboard(webhookUrl).then((ok) => {
          if (ok) {
            notify('success', msg);
          } else {
            notify('error', '复制 Webhook 地址失败，请手动复制');
          }
        });
      },
      onRotateWebhookToken: rotateWebhookToken,
      onUpdateSelectedNode: updateSelectedNode,
      onUpdateSelectedNodeConfig: updateSelectedNodeConfig,
      onConnectNodes: connectNodes,
      onDeleteNode: deleteNodeById,
      onDeleteEdge: deleteEdgeById,
    };
  }, [
    draft,
    dirty,
    saving,
    running,
    canUndo,
    canRedo,
    leftCollapsed,
    rightCollapsed,
    commitHistory,
    undo,
    redo,
    addNodeToDraft,
    saveDraft,
    runCurrentWorkflow,
    deleteCurrentWorkflow,
    selectedNode,
    rightMode,
    runs,
    loadingRuns,
    activeRun,
    config,
    drives,
    tasks,
    webhookUrl,
    visibleWebhookToken,
    rotatingToken,
    loadRuns,
    setActiveRunId,
    rotateWebhookToken,
    updateSelectedNode,
    updateSelectedNodeConfig,
    connectNodes,
    deleteNodeById,
    deleteEdgeById,
  ]);

  return {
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
  };
}
