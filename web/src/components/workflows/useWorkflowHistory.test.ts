import { describe, expect, it } from 'vitest';
import { makeWorkflow } from '../../test/fixtures';
import {
  MAX_WORKFLOW_HISTORY,
  WORKFLOW_HISTORY_COALESCE_MS,
  workflowHistoryReducer,
  type WorkflowHistoryState,
} from './useWorkflowHistory';

const emptyState: WorkflowHistoryState = {
  past: [],
  present: null,
  future: [],
  dirty: false,
  savedBaseline: null,
  lastCoalesceKey: null,
  lastCommitAt: null,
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

  it('clears dirty when undoing back to loaded or saved baseline and restores dirty on redo', () => {
    const base = makeWorkflow({ id: 'wf-dirty', name: 'Original Name' });
    let state = workflowHistoryReducer(emptyState, { type: 'RESET', draft: base });
    expect(state.dirty).toBe(false);

    state = workflowHistoryReducer(state, {
      type: 'COMMIT',
      updater: (prev) => ({ ...prev, name: 'Edited Once' }),
    });
    expect(state.dirty).toBe(true);

    // Undo back to loaded snapshot clears dirty
    state = workflowHistoryReducer(state, { type: 'UNDO' });
    expect(state.present?.name).toBe('Original Name');
    expect(state.dirty).toBe(false);

    // Redo sets dirty back to true
    state = workflowHistoryReducer(state, { type: 'REDO' });
    expect(state.present?.name).toBe('Edited Once');
    expect(state.dirty).toBe(true);

    // Save baseline at "Edited Once", then make a second edit
    state = workflowHistoryReducer(state, { type: 'MARK_SAVED', saved: state.present! });
    expect(state.dirty).toBe(false);

    state = workflowHistoryReducer(state, {
      type: 'COMMIT',
      updater: (prev) => ({ ...prev, name: 'Edited Twice' }),
    });
    expect(state.dirty).toBe(true);

    // Undo back to saved snapshot clears dirty
    state = workflowHistoryReducer(state, { type: 'UNDO' });
    expect(state.present?.name).toBe('Edited Once');
    expect(state.dirty).toBe(false);

    // Undo past saved snapshot back to original makes dirty true again
    state = workflowHistoryReducer(state, { type: 'UNDO' });
    expect(state.present?.name).toBe('Original Name');
    expect(state.dirty).toBe(true);

    // Redo back to saved snapshot clears dirty
    state = workflowHistoryReducer(state, { type: 'REDO' });
    expect(state.present?.name).toBe('Edited Once');
    expect(state.dirty).toBe(false);
  });

  it('coalesces consecutive edits with the same key within 500ms and splits across time, key, or undo boundaries', () => {
    const base = makeWorkflow({ id: 'wf-coal', name: 'Draft' });
    let state = workflowHistoryReducer(emptyState, { type: 'RESET', draft: base });

    // Rapid typing within 500ms collapses into a single history step
    state = workflowHistoryReducer(state, {
      type: 'COMMIT',
      updater: (prev) => ({ ...prev, name: 'Draft 1' }),
      coalesceKey: 'workflow:name',
      timestamp: 1000,
    });
    state = workflowHistoryReducer(state, {
      type: 'COMMIT',
      updater: (prev) => ({ ...prev, name: 'Draft 12' }),
      coalesceKey: 'workflow:name',
      timestamp: 1200,
    });
    state = workflowHistoryReducer(state, {
      type: 'COMMIT',
      updater: (prev) => ({ ...prev, name: 'Draft 123' }),
      coalesceKey: 'workflow:name',
      timestamp: 1000 + WORKFLOW_HISTORY_COALESCE_MS,
    });
    expect(state.past).toHaveLength(1);
    expect(state.present?.name).toBe('Draft 123');

    // Editing after >500ms starts a new history entry
    state = workflowHistoryReducer(state, {
      type: 'COMMIT',
      updater: (prev) => ({ ...prev, name: 'Draft 1234' }),
      coalesceKey: 'workflow:name',
      timestamp: 1000 + WORKFLOW_HISTORY_COALESCE_MS + WORKFLOW_HISTORY_COALESCE_MS + 1,
    });
    expect(state.past).toHaveLength(2);
    expect(state.present?.name).toBe('Draft 1234');

    // Switching to a different coalesce key starts a new history entry immediately
    state = workflowHistoryReducer(state, {
      type: 'COMMIT',
      updater: (prev) => ({ ...prev, description: 'Details' }),
      coalesceKey: 'workflow:description',
      timestamp: 1000 + WORKFLOW_HISTORY_COALESCE_MS * 2 + 10,
    });
    expect(state.past).toHaveLength(3);

    // Undo clears coalescing state so subsequent typing does not merge
    state = workflowHistoryReducer(state, { type: 'UNDO' });
    expect(state.present?.description).toBe(base.description);
    expect(state.past).toHaveLength(2);

    // Undoing remaining two entries returns to clean baseline
    state = workflowHistoryReducer(state, { type: 'UNDO' });
    expect(state.present?.name).toBe('Draft 123');
    expect(state.dirty).toBe(true);

    state = workflowHistoryReducer(state, { type: 'UNDO' });
    expect(state.present?.name).toBe('Draft');
    expect(state.dirty).toBe(false);
  });
});
