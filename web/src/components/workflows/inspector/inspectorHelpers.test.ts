import { describe, expect, it } from 'vitest';
import type { WorkflowEdge, WorkflowNode } from '../../../types/workflows';
import {
  CRON_PRESETS,
  conditionRuleRequiresKeyword,
  conditionRuleRequiresThreshold,
  getAvailableTargetNodes,
  getDefaultConnectionPort,
  getOutgoingEdges,
  normalizeDelaySecondsInput,
  normalizeThresholdInput,
  nudgeCoordinate,
  parseNodeCoordinate,
  resolveConditionRule,
  resolveDedupeFlag,
  resolveTaskSyncMode,
} from './inspectorHelpers';

function makeNode(overrides: Partial<WorkflowNode> = {}): WorkflowNode {
  return {
    id: 'n1',
    kind: 'task_sync',
    label: '同步电影',
    x: 100,
    y: 200,
    config: {},
    on_error: 'stop',
    ...overrides,
  };
}

describe('inspectorHelpers', () => {
  it('exposes the 4 standard cron presets', () => {
    expect(CRON_PRESETS.map((p) => p.val)).toEqual([
      '0 3 * * *',
      '0 */6 * * *',
      '0 4 * * 0',
      '*/30 * * * *',
    ]);
  });

  it('resolves default connection port by node kind', () => {
    expect(getDefaultConnectionPort('condition')).toBe('true');
    expect(getDefaultConnectionPort('trigger_cron')).toBe('out');
    expect(getDefaultConnectionPort('task_sync')).toBe('out');
    expect(getDefaultConnectionPort(undefined)).toBe('out');
  });

  it('filters outgoing edges for a node', () => {
    const edges: WorkflowEdge[] = [
      { id: 'e1', source: 'n1', source_port: 'out', target: 'n2' },
      { id: 'e2', source: 'n2', source_port: 'out', target: 'n3' },
      { id: 'e3', source: 'n1', source_port: 'true', target: 'n3' },
    ];
    expect(getOutgoingEdges(edges, 'n1').map((e) => e.id)).toEqual(['e1', 'e3']);
    expect(getOutgoingEdges(edges, 'n3')).toEqual([]);
  });

  it('computes available target nodes excluding self, trigger nodes, and duplicate port edges', () => {
    const cond = makeNode({ id: 'c1', kind: 'condition', label: '条件分支' });
    const trig = makeNode({ id: 't1', kind: 'trigger_manual', label: '手动触发' });
    const sync = makeNode({ id: 's1', kind: 'task_sync', label: '同步电影' });
    const notify = makeNode({ id: 'm1', kind: 'notify_message', label: '推送消息' });
    const nodes = [cond, trig, sync, notify];
    const edges: WorkflowEdge[] = [
      { id: 'e1', source: 'c1', source_port: 'true', target: 's1' },
      { id: 'e2', source: 'c1', source_port: 'false', target: 'm1' },
    ];

    // On True branch: s1 is already connected, trig is a trigger, c1 is self -> only m1 remains
    expect(getAvailableTargetNodes(nodes, edges, cond, 'true').map((n) => n.id)).toEqual(['m1']);
    // On False branch: m1 is already connected -> only s1 remains
    expect(getAvailableTargetNodes(nodes, edges, cond, 'false').map((n) => n.id)).toEqual(['s1']);

    // For non-condition nodes, always checks 'out' port regardless of passed port value
    const outEdges: WorkflowEdge[] = [{ id: 'e3', source: 's1', source_port: 'out', target: 'm1' }];
    expect(getAvailableTargetNodes(nodes, outEdges, sync, 'true').map((n) => n.id)).toEqual(['c1']);
  });

  it('parses and rounds coordinates and nudges by 10px or 50px with Shift', () => {
    expect(parseNodeCoordinate('124.6')).toBe(125);
    expect(parseNodeCoordinate('-19.2')).toBe(-19);
    expect(parseNodeCoordinate('not-a-number')).toBeNull();
    expect(parseNodeCoordinate('Infinity')).toBeNull();
    expect(parseNodeCoordinate('-Infinity')).toBeNull();

    expect(nudgeCoordinate(100, 1, false)).toBe(110);
    expect(nudgeCoordinate(100, -1, false)).toBe(90);
    expect(nudgeCoordinate(100, 1, true)).toBe(150);
    expect(nudgeCoordinate(100, -1, true)).toBe(50);
  });

  it('evaluates condition rule helpers and normalizes numeric config inputs', () => {
    expect(resolveConditionRule({})).toBe('prev_has_changes');
    expect(resolveConditionRule({ rule: 'payload_contains' })).toBe('payload_contains');

    expect(conditionRuleRequiresThreshold('prev_strm_created_gte')).toBe(true);
    expect(conditionRuleRequiresThreshold('prev_dedupe_found')).toBe(true);
    expect(conditionRuleRequiresThreshold('prev_has_changes')).toBe(false);
    expect(conditionRuleRequiresThreshold(undefined)).toBe(false);

    expect(conditionRuleRequiresKeyword('payload_contains')).toBe(true);
    expect(conditionRuleRequiresKeyword('always_true')).toBe(false);

    expect(normalizeThresholdInput('5')).toBe(5);
    expect(normalizeThresholdInput('2.6')).toBe(3);
    expect(normalizeThresholdInput('0')).toBe(1);
    expect(normalizeThresholdInput('-5')).toBe(1);
    expect(normalizeThresholdInput('Infinity')).toBe(1);
    expect(normalizeThresholdInput('')).toBe(1);

    expect(normalizeDelaySecondsInput('30')).toBe(30);
    expect(normalizeDelaySecondsInput('12.4')).toBe(12);
    expect(normalizeDelaySecondsInput('-10')).toBe(0);
    expect(normalizeDelaySecondsInput('9999')).toBe(3600);
    expect(normalizeDelaySecondsInput('Infinity')).toBe(0);
    expect(normalizeDelaySecondsInput('')).toBe(0);
    expect(normalizeDelaySecondsInput('abc')).toBe(0);
  });

  it('resolves task_sync mode and drive_dedupe default-true flags', () => {
    expect(resolveTaskSyncMode({})).toBe('full_tree');
    expect(resolveTaskSyncMode({ mode: 'incremental_api' })).toBe('incremental_api');

    expect(resolveDedupeFlag({}, 'dry_run')).toBe(true);
    expect(resolveDedupeFlag({ dry_run: true }, 'dry_run')).toBe(true);
    expect(resolveDedupeFlag({ dry_run: false }, 'dry_run')).toBe(false);
    expect(resolveDedupeFlag({}, 'clean_zero_byte_files')).toBe(true);
    expect(resolveDedupeFlag({ clean_empty_dirs: false }, 'clean_empty_dirs')).toBe(false);
  });
});
