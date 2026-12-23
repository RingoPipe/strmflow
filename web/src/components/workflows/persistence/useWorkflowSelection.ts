import { useCallback } from 'react';
import type { WorkflowDefinition } from '../../../types/workflows';
import { getActiveJobsSessionEpoch } from '../../../stores/activeJobsStore';
import { useConfirm } from '../../ui/confirmContext';
import { SWITCH_WORKFLOW_CONFIRM_OPTIONS, type UseWorkflowSelectionOptions } from './types';

export function useWorkflowSelection({
  dirty,
  activeIdRef,
  isSessionActive,
  setActiveId,
  resetHistory,
  resetRuns,
  cancelRunPolling,
  loadRuns,
  onResetSelection,
}: UseWorkflowSelectionOptions) {
  const confirmDialog = useConfirm();

  const selectWorkflow = useCallback(
    async (wf: WorkflowDefinition) => {
      const sessionEpoch = getActiveJobsSessionEpoch();
      if (dirty && !(await confirmDialog(SWITCH_WORKFLOW_CONFIRM_OPTIONS))) {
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
    },
    [
      activeIdRef,
      cancelRunPolling,
      confirmDialog,
      dirty,
      isSessionActive,
      loadRuns,
      onResetSelection,
      resetHistory,
      resetRuns,
      setActiveId,
    ]
  );

  return { selectWorkflow };
}
