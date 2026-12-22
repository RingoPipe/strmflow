import { createContext, useContext } from 'react';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import type { WorkflowDefinition, WorkflowNode, WorkflowRunRecord } from '../../types/workflows';
import type { WorkflowRightMode } from './types';
import type { CommitHistoryOptions } from './useWorkflowHistory';

export interface WorkflowStudioContextValue {
  draft: WorkflowDefinition;
  dirty: boolean;
  saving: boolean;
  running: boolean;
  canUndo: boolean;
  canRedo: boolean;
  leftCollapsed: boolean;
  rightCollapsed: boolean;
  onToggleLeft?: () => void;
  onToggleRight?: () => void;
  onNameChange: (name: string) => void;
  onEnabledChange: (enabled: boolean) => void;
  onUndo: () => void;
  onRedo: () => void;
  onAddNode: (kind: string) => void;
  onSave: () => void;
  onRun: () => void;
  onDeleteWorkflow: () => void;
  selectedNode: WorkflowNode | null;
  rightMode: WorkflowRightMode;
  runs: WorkflowRunRecord[];
  loadingRuns: boolean;
  activeRun: WorkflowRunRecord | null;
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  webhookUrl: string;
  visibleWebhookToken: string;
  rotatingToken: boolean;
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

export const WorkflowStudioContext = createContext<WorkflowStudioContextValue | null>(null);

export function useWorkflowStudioContext(): WorkflowStudioContextValue {
  const ctx = useContext(WorkflowStudioContext);
  if (!ctx) {
    throw new Error('useWorkflowStudioContext must be used within WorkflowStudioProvider');
  }
  return ctx;
}
