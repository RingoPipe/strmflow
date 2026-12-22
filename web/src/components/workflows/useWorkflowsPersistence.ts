import { useCallback, useEffect, useRef, useState } from 'react';
import type { WorkflowDefinition } from '../../types/workflows';
import { isAbortError } from '../../api/client';
import { workflowsApi } from '../../api/workflows';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { getActiveJobsSessionEpoch } from '../../stores/activeJobsStore';
import { notify } from '../../stores/toastStore';
import { getErrorMessage } from '../../utils/error';
import { useConfirm } from '../ui/confirmContext';
import { useWorkflowHistory } from './useWorkflowHistory';
import { useWorkflowMutations } from './useWorkflowMutations';
import { useWorkflowRuns } from './useWorkflowRuns';
import { selectTargetWorkflow, UNSAVED_WORKFLOW_GUARD_OPTIONS } from './workflowPersistenceHelpers';

interface UseWorkflowsPersistenceOptions {
  onResetSelection: () => void;
  onWorkflowCreated: () => void;
  onShowRuns: () => void;
}

export function useWorkflowsPersistence({
  onResetSelection,
  onWorkflowCreated,
  onShowRuns,
}: UseWorkflowsPersistenceOptions) {
  const [workflows, setWorkflows] = useState<WorkflowDefinition[]>([]);
  const [loadingWorkflows, setLoadingWorkflows] = useState(true);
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

  const confirmDialog = useConfirm();
  const workflowsAbortRef = useRef<AbortController | null>(null);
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

  const loadWorkflows = useCallback(
    async (preferId?: string) => {
      workflowsAbortRef.current?.abort();
      const ctrl = new AbortController();
      workflowsAbortRef.current = ctrl;
      setLoadingWorkflows(true);
      try {
        const list = await workflowsApi.listWorkflows({ signal: ctrl.signal });
        if (workflowsAbortRef.current !== ctrl) return;
        setWorkflows(list);
        const target = selectTargetWorkflow(list, preferId, activeId);
        if (target) {
          activeIdRef.current = target.id;
          setActiveId(target.id);
          resetHistory(target);
          void loadRuns(target.id);
        } else {
          activeIdRef.current = '';
          setActiveId('');
          resetHistory(null);
          resetRuns();
        }
      } catch (e: unknown) {
        if (isAbortError(e)) return;
        notify('error', getErrorMessage(e));
      } finally {
        if (workflowsAbortRef.current === ctrl) {
          setLoadingWorkflows(false);
        }
      }
    },
    [activeId, loadRuns, resetHistory, resetRuns]
  );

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
      workflowsAbortRef.current?.abort();
      abortRunRefresh();
    };
  }, [cancelRunPolling, abortRunsLoad, abortRunRefresh]);

  const selectWorkflow = async (wf: WorkflowDefinition) => {
    const sessionEpoch = getActiveJobsSessionEpoch();
    if (
      dirty &&
      !(await confirmDialog({
        title: '切换工作流',
        message: '当前工作流有未保存修改，确认切换吗？',
        confirmLabel: '放弃修改并切换',
      }))
    ) {
      return;
    }
    if (!isSessionActive(sessionEpoch)) return;
    cancelRunPolling();
    activeIdRef.current = wf.id;
    setActiveId(wf.id);
    resetHistory(wf);
    resetRuns();
    onResetSelection();
    void loadRuns(wf.id);
  };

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
