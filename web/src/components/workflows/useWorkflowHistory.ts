import { useCallback, useReducer } from 'react';
import type { WorkflowDefinition } from '../../types/workflows';

export const MAX_WORKFLOW_HISTORY = 50;
export const WORKFLOW_HISTORY_COALESCE_MS = 500;

export interface CommitHistoryOptions {
  coalesceKey?: string;
  timestamp?: number;
}

export interface WorkflowHistoryState {
  past: WorkflowDefinition[];
  present: WorkflowDefinition | null;
  future: WorkflowDefinition[];
  dirty: boolean;
  savedBaseline: string | null;
  lastCoalesceKey?: string | null;
  lastCommitAt?: number | null;
}

type WorkflowHistoryAction =
  | { type: 'RESET'; draft: WorkflowDefinition | null }
  | {
      type: 'COMMIT';
      updater: (prev: WorkflowDefinition) => WorkflowDefinition;
      coalesceKey?: string;
      timestamp?: number;
    }
  | { type: 'UPDATE_PRESENT'; updater: (prev: WorkflowDefinition) => WorkflowDefinition }
  | { type: 'MARK_SAVED'; saved: WorkflowDefinition }
  | { type: 'UNDO' }
  | { type: 'REDO' };

function canonicalizeValue(value: unknown): unknown {
  if (Array.isArray(value)) {
    return value.map(canonicalizeValue);
  }
  if (value !== null && typeof value === 'object') {
    const entries = Object.entries(value as Record<string, unknown>)
      .filter(([, v]) => v !== undefined)
      .sort(([a], [b]) => a.localeCompare(b));
    return Object.fromEntries(entries.map(([k, v]) => [k, canonicalizeValue(v)]));
  }
  return value;
}

export function serializeWorkflowSnapshot(draft: WorkflowDefinition | null): string | null {
  return draft ? JSON.stringify(canonicalizeValue(draft)) : null;
}

const initialState: WorkflowHistoryState = {
  past: [],
  present: null,
  future: [],
  dirty: false,
  savedBaseline: null,
  lastCoalesceKey: null,
  lastCommitAt: null,
};

export function workflowHistoryReducer(
  state: WorkflowHistoryState,
  action: WorkflowHistoryAction
): WorkflowHistoryState {
  switch (action.type) {
    case 'RESET': {
      const nextPresent = action.draft ? structuredClone(action.draft) : null;
      return {
        past: [],
        present: nextPresent,
        future: [],
        dirty: false,
        savedBaseline: serializeWorkflowSnapshot(nextPresent),
        lastCoalesceKey: null,
        lastCommitAt: null,
      };
    }
    case 'COMMIT': {
      if (!state.present) return state;
      const next = action.updater(state.present);
      if (next === state.present) return state;
      const now = action.timestamp ?? Date.now();
      const canCoalesce =
        Boolean(action.coalesceKey) &&
        state.lastCoalesceKey === action.coalesceKey &&
        state.lastCommitAt !== null &&
        state.lastCommitAt !== undefined &&
        now - state.lastCommitAt <= WORKFLOW_HISTORY_COALESCE_MS &&
        state.past.length > 0;
      const nextPast = canCoalesce
        ? state.past
        : [...state.past, state.present].slice(-MAX_WORKFLOW_HISTORY);
      return {
        past: nextPast,
        present: next,
        future: [],
        dirty: serializeWorkflowSnapshot(next) !== state.savedBaseline,
        savedBaseline: state.savedBaseline,
        lastCoalesceKey: action.coalesceKey ?? null,
        lastCommitAt: action.coalesceKey ? now : null,
      };
    }
    case 'UPDATE_PRESENT': {
      if (!state.present) return state;
      const next = action.updater(state.present);
      if (next === state.present) return state;
      return {
        ...state,
        present: next,
        dirty: serializeWorkflowSnapshot(next) !== state.savedBaseline,
        lastCoalesceKey: null,
        lastCommitAt: null,
      };
    }
    case 'MARK_SAVED': {
      const cloned = structuredClone(action.saved);
      return {
        ...state,
        present: cloned,
        dirty: false,
        savedBaseline: serializeWorkflowSnapshot(cloned),
        lastCoalesceKey: null,
        lastCommitAt: null,
      };
    }
    case 'UNDO': {
      if (!state.present || state.past.length === 0) return state;
      const previous = state.past[state.past.length - 1];
      const nextPast = state.past.slice(0, -1);
      const nextFuture = [state.present, ...state.future].slice(0, MAX_WORKFLOW_HISTORY);
      return {
        past: nextPast,
        present: previous,
        future: nextFuture,
        dirty: serializeWorkflowSnapshot(previous) !== state.savedBaseline,
        savedBaseline: state.savedBaseline,
        lastCoalesceKey: null,
        lastCommitAt: null,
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
        dirty: serializeWorkflowSnapshot(next) !== state.savedBaseline,
        savedBaseline: state.savedBaseline,
        lastCoalesceKey: null,
        lastCommitAt: null,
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
