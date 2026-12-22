import { describe, expect, it } from 'vitest';
import { makeWorkflow } from '../../test/fixtures';
import type { WorkflowRunRecord } from '../../types/workflows';
import {
  buildCreateWorkflowRequest,
  buildNodeRunMap,
  formatRunCompletedNotice,
  replaceWorkflowInList,
  selectActiveRun,
  selectTargetWorkflow,
} from './workflowPersistenceHelpers';

function makeRun(overrides: Partial<WorkflowRunRecord> = {}): WorkflowRunRecord {
  return {
    id: 'run-1',
    workflow_id: 'wf-1',
    workflow_name: 'Pipeline',
    trigger_source: 'manual',
    status: 'success',
    started_at: '2026-01-01T00:00:00Z',
    duration_ms: 120,
    summary: 'Done',
    node_runs: [
      {
        node_id: 'n1',
        kind: 'trigger_manual',
        label: 'Trigger',
        status: 'success',
        duration_ms: 10,
        summary: 'OK',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
    ],
    ...overrides,
  };
}

describe('workflowPersistenceHelpers', () => {
  it('selects preferred, current active, or first workflow from list', () => {
    const wf1 = makeWorkflow({ id: 'wf-1', name: 'One' });
    const wf2 = makeWorkflow({ id: 'wf-2', name: 'Two' });

    expect(selectTargetWorkflow([wf1, wf2], 'wf-2', 'wf-1')?.id).toBe('wf-2');
    expect(selectTargetWorkflow([wf1, wf2], undefined, 'wf-2')?.id).toBe('wf-2');
    expect(selectTargetWorkflow([wf1, wf2], 'missing', 'wf-2')?.id).toBe('wf-1');
    expect(selectTargetWorkflow([], undefined, '')).toBeNull();
  });

  it('selects active run by id with fallback to first run or null', () => {
    const r1 = makeRun({ id: 'r1' });
    const r2 = makeRun({ id: 'r2' });

    expect(selectActiveRun([r1, r2], 'r2')?.id).toBe('r2');
    expect(selectActiveRun([r1, r2], 'missing')?.id).toBe('r1');
    expect(selectActiveRun([], 'r1')).toBeNull();
  });

  it('builds nodeRunMap from activeRun node_runs', () => {
    expect(buildNodeRunMap(null)).toEqual({});
    const run = makeRun();
    const map = buildNodeRunMap(run);
    expect(Object.keys(map)).toEqual(['n1']);
    expect(map.n1?.summary).toBe('OK');
  });

  it('builds create workflow payload from template or blank defaults', () => {
    const blank = buildCreateWorkflowRequest(undefined, 2);
    expect(blank.name).toBe('新工作流 3');
    expect(blank.enabled).toBe(true);
    expect(blank.nodes).toHaveLength(1);
    expect(blank.webhook_token).toBe('');

    const fromTemplate = buildCreateWorkflowRequest({ name: 'Custom', enabled: false }, 2);
    expect(fromTemplate.name).toBe('Custom');
    expect(fromTemplate.enabled).toBe(false);
    expect(fromTemplate.nodes).toEqual([]);
    expect(fromTemplate.edges).toEqual([]);
  });

  it('replaces matching workflow in list without mutating others', () => {
    const wf1 = makeWorkflow({ id: 'wf-1', name: 'Old' });
    const wf2 = makeWorkflow({ id: 'wf-2', name: 'Keep' });
    const updated = { ...wf1, name: 'New' };

    const next = replaceWorkflowInList([wf1, wf2], updated);
    expect(next[0]?.name).toBe('New');
    expect(next[1]).toBe(wf2);
  });

  it('formats run completion notice based on status', () => {
    expect(formatRunCompletedNotice('Flow A', { status: 'success', summary: 'All ok' })).toEqual({
      type: 'success',
      message: '工作流「Flow A」运行完成：All ok',
    });
    expect(formatRunCompletedNotice('Flow B', { status: 'failed', summary: '1 error' })).toEqual({
      type: 'info',
      message: '工作流「Flow B」运行完成：1 error',
    });
  });
});
