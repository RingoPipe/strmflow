import { useCallback, useReducer } from 'react';
import type { WorkflowDefinition } from '../../types/workflows';
import {
  MAX_WORKFLOW_HISTORY,
  WORKFLOW_HISTORY_COALESCE_MS,
  type CommitHistoryOptions,
  type WorkflowHistoryState,
} from './history/types';
import { serializeWorkflowSnapshot } from './history/snapshot';
import {
  initialWorkflowHistoryState,
  workflowHistoryReducer,
} from './history/workflowHistoryReducer';

export {
  MAX_WORKFLOW_HISTORY,
  WORKFLOW_HISTORY_COALESCE_MS,
  serializeWorkflowSnapshot,
  workflowHistoryReducer,
  type CommitHistoryOptions,
  type WorkflowHistoryState,
};

export function useWorkflowHistory() {
  const [state, dispatch] = useReducer(workflowHistoryReducer, initialWorkflowHistoryState);

  const reset = useCallback((draft: WorkflowDefinition | null) => {
    dispatch({ type: 'RESET', draft });
  }, []);

  const commit = useCallback(
    (updater: (prev: WorkflowDefinition) => WorkflowDefinition, options?: CommitHistoryOptions) => {
      dispatch({
        type: 'COMMIT',
        updater,
        coalesceKey: options?.coalesceKey,
        timestamp: options?.timestamp ?? Date.now(),
      });
    },
    []
  );

  const updatePresent = useCallback((updater: (prev: WorkflowDefinition) => WorkflowDefinition) => {
    dispatch({ type: 'UPDATE_PRESENT', updater });
  }, []);

  const markSaved = useCallback((saved: WorkflowDefinition) => {
    dispatch({ type: 'MARK_SAVED', saved });
  }, []);

  const undo = useCallback(() => {
    dispatch({ type: 'UNDO' });
  }, []);

  const redo = useCallback(() => {
    dispatch({ type: 'REDO' });
  }, []);

  return {
    draft: state.present,
    dirty: state.dirty,
    canUndo: state.past.length > 0,
    canRedo: state.future.length > 0,
    reset,
    commit,
    updatePresent,
    markSaved,
    undo,
    redo,
  };
}
