import { describe, expect, it } from 'vitest';
import { makeWorkflow } from '../../../test/fixtures';
import { initialWorkflowHistoryState, workflowHistoryReducer } from './workflowHistoryReducer';

describe('workflowHistoryReducer edge cases', () => {
  it('handles RESET with null and guards no-op actions when present is null', () => {
    const resetNull = workflowHistoryReducer(initialWorkflowHistoryState, {
      type: 'RESET',
      draft: null,
    });
    expect(resetNull.present).toBeNull();
    expect(resetNull.savedBaseline).toBeNull();
    expect(resetNull.dirty).toBe(false);

    expect(
      workflowHistoryReducer(resetNull, {
        type: 'COMMIT',
        updater: (prev) => ({ ...prev, name: 'No-op' }),
      })
    ).toBe(resetNull);

    expect(
      workflowHistoryReducer(resetNull, {
        type: 'UPDATE_PRESENT',
        updater: (prev) => ({ ...prev, name: 'No-op' }),
      })
    ).toBe(resetNull);

    expect(workflowHistoryReducer(resetNull, { type: 'UNDO' })).toBe(resetNull);
    expect(workflowHistoryReducer(resetNull, { type: 'REDO' })).toBe(resetNull);
  });

  it('returns the same state reference when COMMIT or UPDATE_PRESENT updater returns prev unchanged', () => {
    const base = makeWorkflow({ id: 'wf-same', name: 'Same' });
    const initialized = workflowHistoryReducer(initialWorkflowHistoryState, {
      type: 'RESET',
      draft: base,
    });

    expect(
      workflowHistoryReducer(initialized, {
        type: 'COMMIT',
        updater: (prev) => prev,
      })
    ).toBe(initialized);

    expect(
      workflowHistoryReducer(initialized, {
        type: 'UPDATE_PRESENT',
        updater: (prev) => prev,
      })
    ).toBe(initialized);
  });

  it('updates present without pushing to past and clears coalescing state on UPDATE_PRESENT', () => {
    const base = makeWorkflow({ id: 'wf-upd', name: 'Initial' });
    let state = workflowHistoryReducer(initialWorkflowHistoryState, {
      type: 'RESET',
      draft: base,
    });

    state = workflowHistoryReducer(state, {
      type: 'COMMIT',
      updater: (prev) => ({ ...prev, name: 'Step 1' }),
      coalesceKey: 'workflow:name',
      timestamp: 1000,
    });
    expect(state.past).toHaveLength(1);
    expect(state.lastCoalesceKey).toBe('workflow:name');

    state = workflowHistoryReducer(state, {
      type: 'UPDATE_PRESENT',
      updater: (prev) => ({ ...prev, name: 'Live Drag' }),
    });
    expect(state.past).toHaveLength(1);
    expect(state.present?.name).toBe('Live Drag');
    expect(state.dirty).toBe(true);
    expect(state.lastCoalesceKey).toBeNull();
    expect(state.lastCommitAt).toBeNull();
  });

  it('clones saved workflow on MARK_SAVED and resets dirty state', () => {
    const base = makeWorkflow({ id: 'wf-save', name: 'Original' });
    let state = workflowHistoryReducer(initialWorkflowHistoryState, {
      type: 'RESET',
      draft: base,
    });
    const saved = makeWorkflow({ id: 'wf-save', name: 'Saved Name' });

    state = workflowHistoryReducer(state, { type: 'MARK_SAVED', saved });
    expect(state.dirty).toBe(false);
    expect(state.present).toEqual(saved);
    expect(state.present).not.toBe(saved);
  });
});
