import { describe, expect, it } from 'vitest';
import { makeWorkflow } from '../../../test/fixtures';
import { serializeWorkflowSnapshot } from './snapshot';

describe('serializeWorkflowSnapshot', () => {
  it('returns null when draft is null', () => {
    expect(serializeWorkflowSnapshot(null)).toBeNull();
  });

  it('produces identical output regardless of object key order and strips undefined values', () => {
    const wfA = makeWorkflow({
      id: 'wf-1',
      name: 'Canonical',
      description: 'Desc',
      nodes: [
        {
          id: 'n1',
          kind: 'trigger_cron',
          label: 'Trigger',
          x: 10,
          y: 20,
          on_error: 'stop',
          config: { cron: '0 3 * * *', extra: undefined, enabled: true },
        },
      ],
    });
    const wfB = makeWorkflow({
      description: 'Desc',
      name: 'Canonical',
      id: 'wf-1',
      nodes: [
        {
          y: 20,
          x: 10,
          label: 'Trigger',
          kind: 'trigger_cron',
          id: 'n1',
          on_error: 'stop',
          config: { enabled: true, cron: '0 3 * * *' },
        },
      ],
    });

    const serializedA = serializeWorkflowSnapshot(wfA);
    const serializedB = serializeWorkflowSnapshot(wfB);

    expect(serializedA).not.toBeNull();
    expect(serializedA).toBe(serializedB);
    expect(serializedA).not.toContain('extra');
  });

  it('preserves array order while canonicalizing nested objects inside arrays', () => {
    const wf = makeWorkflow({
      id: 'wf-arr',
      nodes: [
        {
          id: 'n1',
          kind: 'trigger_cron',
          label: 'First',
          x: 0,
          y: 0,
          on_error: 'stop',
          config: { b: 2, a: 1 },
        },
        {
          id: 'n2',
          kind: 'task_sync',
          label: 'Second',
          x: 100,
          y: 0,
          on_error: 'continue',
          config: { d: 4, c: 3 },
        },
      ],
    });
    const reordered = makeWorkflow({
      id: 'wf-arr',
      nodes: [wf.nodes[1], wf.nodes[0]],
    });

    const s1 = serializeWorkflowSnapshot(wf);
    const s2 = serializeWorkflowSnapshot(reordered);

    expect(s1).not.toBe(s2);
    expect(s1).toContain('"config":{"a":1,"b":2}');
    expect(s1).toContain('"config":{"c":3,"d":4}');
  });
});
