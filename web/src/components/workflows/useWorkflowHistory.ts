import { useCallback, useReducer } from 'react';
import type { WorkflowDefinition } from '../../types';

export const MAX_WORKFLOW_HISTORY = 50;

export interface WorkflowHistoryState {
  past: WorkflowDefinition[];
  present: WorkflowDefinition | null;
  future: WorkflowDefinition[];
  dirty: boolean;
}

type WorkflowHistoryAction =
  | { type: 'RESET'; draft: WorkflowDefinition | null }
  | { type: 'COMMIT'; updater: (prev: WorkflowDefinition) => WorkflowDefinition }
  | { type: 'UPDATE_PRESENT'; updater: (prev: WorkflowDefinition) => WorkflowDefinition }
  | { type: 'MARK_SAVED'; saved: WorkflowDefinition }
  | { type: 'UNDO' }
  | { type: 'REDO' };

const initialState: WorkflowHistoryState = {
  past: [],
  present: null,
  future: [],
  dirty: false,
};

export function workflowHistoryReducer(
  state: WorkflowHistoryState,
  action: WorkflowHistoryAction
): WorkflowHistoryState {
  switch (action.type) {
    case 'RESET':
      return {
        past: [],
        present: action.draft ? structuredClone(action.draft) : null,
        future: [],
        dirty: false,
      };
    case 'COMMIT': {
      if (!state.present) return state;
      const next = action.updater(state.present);
      if (next === state.present) return state;
      const nextPast = [...state.past, state.present].slice(-MAX_WORKFLOW_HISTORY);
      return {
        past: nextPast,
        present: next,
        future: [],
        dirty: true,
      };
    }
    case 'UPDATE_PRESENT': {
      if (!state.present) return state;
      const next = action.updater(state.present);
      if (next === state.present) return state;
      return {
        ...state,
        present: next,
        dirty: true,
      };
    }
    case 'MARK_SAVED':
      return {
        ...state,
        present: structuredClone(action.saved),
        dirty: false,
      };
    case 'UNDO': {
      if (!state.present || state.past.length === 0) return state;
      const previous = state.past[state.past.length - 1];
      const nextPast = state.past.slice(0, -1);
      const nextFuture = [state.present, ...state.future].slice(0, MAX_WORKFLOW_HISTORY);
      return {
        past: nextPast,
        present: previous,
        future: nextFuture,
        dirty: true,
      };
    }
    case 'REDO': {
      if (!state.present || state.future.length === 0) return state;
      const [next, ...restFuture] = state.future;
      const nextPast = [...state.past, state.present].slice(-MAX_WORKFLOW_HISTORY);
      return {
        past: nextPast,
        present: next,
        future: restFuture,
        dirty: true,
      };
    }
    default:
      return state;
  }
}

export function useWorkflowHistory() {
  const [state, dispatch] = useReducer(workflowHistoryReducer, initialState);

  const reset = useCallback((draft: WorkflowDefinition | null) => {
    dispatch({ type: 'RESET', draft });
  }, []);

  const commit = useCallback((updater: (prev: WorkflowDefinition) => WorkflowDefinition) => {
    dispatch({ type: 'COMMIT', updater });
  }, []);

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
