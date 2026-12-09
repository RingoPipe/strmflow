import { describe, expect, it } from 'vitest';
import { makeWorkflow } from '../../test/fixtures';
import {
  MAX_WORKFLOW_HISTORY,
  workflowHistoryReducer,
  type WorkflowHistoryState,
} from './useWorkflowHistory';

const emptyState: WorkflowHistoryState = {
  past: [],
  present: null,
  future: [],
  dirty: false,
};

describe('workflowHistoryReducer', () => {
  it('commits changes, supports undo/redo, clears future on new commit, and caps stacks at 50 entries', () => {
    const base = makeWorkflow({ id: 'wf-h', name: 'History WF' });
    let state = workflowHistoryReducer(emptyState, { type: 'RESET', draft: base });
    expect(state.dirty).toBe(false);
    expect(state.past).toHaveLength(0);
    expect(state.future).toHaveLength(0);

    // Push 60 commits and verify past stack is capped at MAX_WORKFLOW_HISTORY (50)
    for (let i = 1; i <= 60; i++) {
      state = workflowHistoryReducer(state, {
        type: 'COMMIT',
        updater: (prev) => ({
          ...prev,
          nodes: prev.nodes.map((n, idx) => (idx === 0 ? { ...n, x: i * 10 } : n)),
        }),
      });
    }
    expect(state.past).toHaveLength(MAX_WORKFLOW_HISTORY);
    expect(state.present?.nodes[0].x).toBe(600);
    expect(state.dirty).toBe(true);

    // Undo twice
    state = workflowHistoryReducer(state, { type: 'UNDO' });
    expect(state.present?.nodes[0].x).toBe(590);
    expect(state.future).toHaveLength(1);

    state = workflowHistoryReducer(state, { type: 'UNDO' });
    expect(state.present?.nodes[0].x).toBe(580);
    expect(state.future).toHaveLength(2);

    // Redo once
    state = workflowHistoryReducer(state, { type: 'REDO' });
    expect(state.present?.nodes[0].x).toBe(590);
    expect(state.future).toHaveLength(1);

    // New commit clears future stack
    state = workflowHistoryReducer(state, {
      type: 'COMMIT',
      updater: (prev) => ({
        ...prev,
        nodes: prev.nodes.map((n, idx) => (idx === 0 ? { ...n, x: 990 } : n)),
      }),
    });
    expect(state.present?.nodes[0].x).toBe(990);
    expect(state.future).toHaveLength(0);

    // Mark saved clears dirty flag
    state = workflowHistoryReducer(state, { type: 'MARK_SAVED', saved: state.present! });
    expect(state.dirty).toBe(false);
  });
});
