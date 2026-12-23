import type { Dispatch, MutableRefObject, SetStateAction } from 'react';
import type { WorkflowDefinition } from '../../../types/workflows';

export interface UseWorkflowsPersistenceOptions {
  onResetSelection: () => void;
  onWorkflowCreated: () => void;
  onShowRuns: () => void;
}

export interface UseWorkflowListLoaderOptions {
  activeId: string;
  activeIdRef: MutableRefObject<string>;
  setActiveId: Dispatch<SetStateAction<string>>;
  setWorkflows: Dispatch<SetStateAction<WorkflowDefinition[]>>;
  resetHistory: (draft: WorkflowDefinition | null) => void;
  loadRuns: (wfId: string) => Promise<void>;
  resetRuns: () => void;
}

export interface UseWorkflowSelectionOptions {
  dirty: boolean;
  activeIdRef: MutableRefObject<string>;
  isSessionActive: (sessionEpoch: number) => boolean;
  setActiveId: Dispatch<SetStateAction<string>>;
  resetHistory: (draft: WorkflowDefinition | null) => void;
  resetRuns: () => void;
  cancelRunPolling: () => void;
  loadRuns: (wfId: string) => Promise<void>;
  onResetSelection: () => void;
}

export const SWITCH_WORKFLOW_CONFIRM_OPTIONS = {
  title: '切换工作流',
  message: '当前工作流有未保存修改，确认切换吗？',
  confirmLabel: '放弃修改并切换',
} as const;
