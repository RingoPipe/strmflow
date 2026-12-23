import { useCallback, useEffect, useRef, useState } from 'react';
import type { WorkflowDefinition } from '../../types/workflows';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { getActiveJobsSessionEpoch } from '../../stores/activeJobsStore';
import type { UseWorkflowsPersistenceOptions } from './persistence/types';
import { useWorkflowListLoader } from './persistence/useWorkflowListLoader';
import { useWorkflowSelection } from './persistence/useWorkflowSelection';
import { useWorkflowHistory } from './useWorkflowHistory';
import { useWorkflowMutations } from './useWorkflowMutations';
import { useWorkflowRuns } from './useWorkflowRuns';
import { UNSAVED_WORKFLOW_GUARD_OPTIONS } from './workflowPersistenceHelpers';

export function useWorkflowsPersistence({
  onResetSelection,
  onWorkflowCreated,
  onShowRuns,
}: UseWorkflowsPersistenceOptions) {
  const [workflows, setWorkflows] = useState<WorkflowDefinition[]>([]);
  const [activeId, setActiveId] = useState<string>('');
  const activeIdRef = useRef<string>(activeId);
  activeIdRef.current = activeId;

  const {
    draft,
    dirty,
    canUndo,
    canRedo,
    reset: resetHistory,
    commit: commitHistory,
    updatePresent,
    markSaved,
    undo,
    redo,
  } = useWorkflowHistory();

  const mountedRef = useRef(true);
  const isSessionActive = useCallback(
    (sessionEpoch: number) => mountedRef.current && getActiveJobsSessionEpoch() === sessionEpoch,
    []
  );

  const {
    runs,
    loadingRuns,
    activeRun,
    nodeRunMap,
    setActiveRunId,
    loadRuns,
    resetRuns,
    clearJobPollTimer,
    scheduleJobPoll,
    cancelRunPolling,
    startRunPolling,
    abortRunsLoad,
  } = useWorkflowRuns({
    activeIdRef,
    isSessionActive,
    onShowRuns,
    onWorkflowsRefreshed: setWorkflows,
  });

  useUnsavedChangesGuard(dirty, UNSAVED_WORKFLOW_GUARD_OPTIONS);

  const { loadingWorkflows, loadWorkflows, abortWorkflowsLoad } = useWorkflowListLoader({
    activeId,
    activeIdRef,
    setActiveId,
    setWorkflows,
    resetHistory,
    loadRuns,
    resetRuns,
  });

  const {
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
  } = useWorkflowMutations({
    workflowsCount: workflows.length,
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
  });

  const loadWorkflowsRef = useRef(loadWorkflows);
  loadWorkflowsRef.current = loadWorkflows;

  useEffect(() => {
    mountedRef.current = true;
    void loadWorkflowsRef.current();
    return () => {
      mountedRef.current = false;
      cancelRunPolling();
      abortRunsLoad();
      abortWorkflowsLoad();
      abortRunRefresh();
    };
  }, [cancelRunPolling, abortRunsLoad, abortWorkflowsLoad, abortRunRefresh]);

  const { selectWorkflow } = useWorkflowSelection({
    dirty,
    activeIdRef,
    isSessionActive,
    setActiveId,
    resetHistory,
    resetRuns,
    cancelRunPolling,
    loadRuns,
    onResetSelection,
  });

  return {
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
    updatePresent,
    undo,
    redo,
    loadRuns,
    selectWorkflow,
    createNewWorkflow,
    saveDraft,
    runCurrentWorkflow,
    rotateWebhookToken,
    deleteCurrentWorkflow,
  };
}
