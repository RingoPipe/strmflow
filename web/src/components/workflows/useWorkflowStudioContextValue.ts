import { useMemo } from 'react';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import type { WorkflowDefinition, WorkflowNode, WorkflowRunRecord } from '../../types/workflows';
import type { WorkflowRightMode } from './types';
import type { CommitHistoryOptions } from './useWorkflowHistory';
import type { WorkflowStudioContextValue } from './workflowStudioContext';

export interface UseWorkflowStudioContextValueOptions {
  draft: WorkflowDefinition | null;
  config: AppConfig | null;
  dirty: boolean;
  saving: boolean;
  running: boolean;
  canUndo: boolean;
  canRedo: boolean;
  leftCollapsed: boolean;
  rightCollapsed: boolean;
  selectedNode: WorkflowNode | null;
  rightMode: WorkflowRightMode;
  runs: WorkflowRunRecord[];
  loadingRuns: boolean;
  activeRun: WorkflowRunRecord | null;
  drives: DriveRecord[];
  tasks: SyncTask[];
  webhookUrl: string;
  visibleWebhookToken: string;
  rotatingToken: boolean;
  onToggleLeft: () => void;
  onToggleRight: () => void;
  onNameChange: (name: string) => void;
  onEnabledChange: (enabled: boolean) => void;
  onUndo: () => void;
  onRedo: () => void;
  onAddNode: (kind: string) => void;
  onSave: () => void;
  onRun: () => void;
  onDeleteWorkflow: () => void;
  onSetRightMode: (mode: WorkflowRightMode) => void;
  onRefreshRuns: () => void;
  onSelectRun: (runId: string) => void;
  onSelectNode: (nodeId: string) => void;
  onDescriptionChange: (description: string) => void;
  onCopyWebhook: (message: string) => void;
  onRotateWebhookToken: () => void;
  onUpdateSelectedNode: (
    patch: Partial<WorkflowNode>,
    options?: boolean | CommitHistoryOptions
  ) => void;
  onUpdateSelectedNodeConfig: (patch: Record<string, unknown>) => void;
  onConnectNodes: (source: string, sourcePort: string, target: string) => void;
  onDeleteNode: (id: string) => void;
  onDeleteEdge: (id: string) => void;
}

export function useWorkflowStudioContextValue({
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
  onToggleLeft,
  onToggleRight,
  onNameChange,
  onEnabledChange,
  onUndo,
  onRedo,
  onAddNode,
  onSave,
  onRun,
  onDeleteWorkflow,
  onSetRightMode,
  onRefreshRuns,
  onSelectRun,
  onSelectNode,
  onDescriptionChange,
  onCopyWebhook,
  onRotateWebhookToken,
  onUpdateSelectedNode,
  onUpdateSelectedNodeConfig,
  onConnectNodes,
  onDeleteNode,
  onDeleteEdge,
}: UseWorkflowStudioContextValueOptions): WorkflowStudioContextValue | null {
  return useMemo<WorkflowStudioContextValue | null>(() => {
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
      onToggleLeft,
      onToggleRight,
      onNameChange,
      onEnabledChange,
      onUndo,
      onRedo,
      onAddNode,
      onSave,
      onRun,
      onDeleteWorkflow,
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
      onSetRightMode,
      onRefreshRuns,
      onSelectRun,
      onSelectNode,
      onDescriptionChange,
      onCopyWebhook,
      onRotateWebhookToken,
      onUpdateSelectedNode,
      onUpdateSelectedNodeConfig,
      onConnectNodes,
      onDeleteNode,
      onDeleteEdge,
    };
  }, [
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
    onToggleLeft,
    onToggleRight,
    onNameChange,
    onEnabledChange,
    onUndo,
    onRedo,
    onAddNode,
    onSave,
    onRun,
    onDeleteWorkflow,
    onSetRightMode,
    onRefreshRuns,
    onSelectRun,
    onSelectNode,
    onDescriptionChange,
    onCopyWebhook,
    onRotateWebhookToken,
    onUpdateSelectedNode,
    onUpdateSelectedNodeConfig,
    onConnectNodes,
    onDeleteNode,
    onDeleteEdge,
  ]);
}
