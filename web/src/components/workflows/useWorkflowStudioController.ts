import { useMemo } from 'react';
import { useAppConfig, useDrives, useTasks } from '../../stores/appDomainsStore';
import { useWorkflowGraphActions } from './useWorkflowGraphActions';
import { useWorkflowShortcuts } from './useWorkflowShortcuts';
import { useWorkflowStudioActions } from './useWorkflowStudioActions';
import { useWorkflowStudioContextValue } from './useWorkflowStudioContextValue';
import { useWorkflowStudioUiState } from './useWorkflowStudioUiState';
import { useWorkflowsPersistence } from './useWorkflowsPersistence';

export function useWorkflowStudioController() {
  const config = useAppConfig();
  const drives = useDrives();
  const tasks = useTasks();

  const {
    selectedNodeId,
    selectedEdgeId,
    showTemplates,
    rightMode,
    leftCollapsed,
    rightCollapsed,
    setSelectedNodeId,
    setSelectedEdgeId,
    setRightMode,
    handleResetSelection,
    handleWorkflowCreated,
    handleShowRuns,
    handleToggleTemplates,
    handleSelectNodeFromCanvas,
    handleSelectNode,
    handleToggleLeft,
    handleToggleRight,
  } = useWorkflowStudioUiState();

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

  const {
    visibleWebhookToken,
    webhookUrl,
    handleNameChange,
    handleEnabledChange,
    handleDescriptionChange,
    handleRefreshRuns,
    handleCopyWebhook,
  } = useWorkflowStudioActions({
    draft,
    config,
    revealedTokens,
    commitHistory,
    loadRuns,
  });

  const studioContextValue = useWorkflowStudioContextValue({
    draft,
    config,
    dirty,
    saving,
    running,
    canUndo,
    canRedo,
    leftCollapsed,
    rightCollapsed,
    selectedNode,
    rightMode,
    runs,
    loadingRuns,
    activeRun,
    drives,
    tasks,
    webhookUrl,
    visibleWebhookToken,
    rotatingToken,
    onToggleLeft: handleToggleLeft,
    onToggleRight: handleToggleRight,
    onNameChange: handleNameChange,
    onEnabledChange: handleEnabledChange,
    onUndo: undo,
    onRedo: redo,
    onAddNode: addNodeToDraft,
    onSave: saveDraft,
    onRun: runCurrentWorkflow,
    onDeleteWorkflow: deleteCurrentWorkflow,
    onSetRightMode: setRightMode,
    onRefreshRuns: handleRefreshRuns,
    onSelectRun: setActiveRunId,
    onSelectNode: handleSelectNode,
    onDescriptionChange: handleDescriptionChange,
    onCopyWebhook: handleCopyWebhook,
    onRotateWebhookToken: rotateWebhookToken,
    onUpdateSelectedNode: updateSelectedNode,
    onUpdateSelectedNodeConfig: updateSelectedNodeConfig,
    onConnectNodes: connectNodes,
    onDeleteNode: deleteNodeById,
    onDeleteEdge: deleteEdgeById,
  });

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
