import type { Dispatch, MutableRefObject, SetStateAction } from 'react';
import type { WorkflowDefinition } from '../../types/workflows';
import { useWorkflowLifecycleMutations } from './useWorkflowLifecycleMutations';
import { useWorkflowRunMutation } from './useWorkflowRunMutation';
import { useWorkflowTokenMutation } from './useWorkflowTokenMutation';

export interface UseWorkflowMutationsOptions {
  workflowsCount: number;
  draft: WorkflowDefinition | null;
  dirty: boolean;
  activeIdRef: MutableRefObject<string>;
  mountedRef: MutableRefObject<boolean>;
  isSessionActive: (sessionEpoch: number) => boolean;
  setWorkflows: Dispatch<SetStateAction<WorkflowDefinition[]>>;
  markSaved: (saved: WorkflowDefinition) => void;
  loadWorkflows: (preferId?: string) => Promise<void>;
  loadRuns: (wfId: string) => Promise<void>;
  setActiveRunId: Dispatch<SetStateAction<string>>;
  cancelRunPolling: () => void;
  startRunPolling: (wfId: string, wfName: string, runId: string) => void;
  clearJobPollTimer: () => void;
  scheduleJobPoll: (sessionEpoch: number, delayMs?: number) => void;
  onResetSelection: () => void;
  onWorkflowCreated: () => void;
  onShowRuns: () => void;
}

export function useWorkflowMutations({
  workflowsCount,
  draft,
  dirty,
  activeIdRef,
  mountedRef,
  isSessionActive,
  setWorkflows,
  markSaved,
  loadWorkflows,
  loadRuns,
  setActiveRunId,
  cancelRunPolling,
  startRunPolling,
  clearJobPollTimer,
  scheduleJobPoll,
  onResetSelection,
  onWorkflowCreated,
  onShowRuns,
}: UseWorkflowMutationsOptions) {
  const { rotatingToken, revealedTokens, revealToken, rotateWebhookToken } =
    useWorkflowTokenMutation({
      draft,
      mountedRef,
      isSessionActive,
    });

  const { saving, createNewWorkflow, saveDraft, deleteCurrentWorkflow } =
    useWorkflowLifecycleMutations({
      workflowsCount,
      draft,
      dirty,
      activeIdRef,
      mountedRef,
      isSessionActive,
      setWorkflows,
      markSaved,
      loadWorkflows,
      cancelRunPolling,
      onResetSelection,
      onWorkflowCreated,
      onRevealToken: revealToken,
    });

  const { running, runCurrentWorkflow, abortRunRefresh } = useWorkflowRunMutation({
    draft,
    dirty,
    activeIdRef,
    mountedRef,
    isSessionActive,
    setWorkflows,
    saveDraft,
    loadRuns,
    setActiveRunId,
    cancelRunPolling,
    startRunPolling,
    clearJobPollTimer,
    scheduleJobPoll,
    onShowRuns,
  });

  return {
    saving,
    running,
    rotatingToken,
    revealedTokens,
    createNewWorkflow,
    saveDraft,
    runCurrentWorkflow,
    rotateWebhookToken,
    deleteCurrentWorkflow,
    abortRunRefresh,
  };
}
