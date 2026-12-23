import { serializeWorkflowSnapshot } from './snapshot';
import {
  MAX_WORKFLOW_HISTORY,
  WORKFLOW_HISTORY_COALESCE_MS,
  type WorkflowHistoryAction,
  type WorkflowHistoryState,
} from './types';

export const initialWorkflowHistoryState: WorkflowHistoryState = {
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
