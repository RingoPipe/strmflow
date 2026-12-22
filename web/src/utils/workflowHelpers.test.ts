import { describe, expect, it } from 'vitest';
import type { WorkflowEdge, WorkflowNode } from '../types/workflows';
import {
  NODE_H,
  NODE_W,
  autoLayoutGraph,
  getOutputPortOffset,
  summarizeNodeConfig,
} from './workflowHelpers';

function makeNode(
  id: string,
  kind = 'task_sync',
  config: Record<string, unknown> = {}
): WorkflowNode {
  return {
    id,
    kind: kind as WorkflowNode['kind'],
    label: id,
    x: 0,
    y: 0,
    config,
    on_error: 'stop',
  };
}

describe('autoLayoutGraph', () => {
  it('returns empty array unchanged', () => {
    expect(autoLayoutGraph([], [])).toEqual([]);
  });

  it('assigns topological layers and non-overlapping coordinates for branching DAGs', () => {
    const nodes = [makeNode('a'), makeNode('b'), makeNode('c'), makeNode('d')];
    const edges: WorkflowEdge[] = [
      { id: 'e1', source: 'a', source_port: 'out', target: 'b' },
      { id: 'e2', source: 'a', source_port: 'out', target: 'c' },
      { id: 'e3', source: 'b', source_port: 'out', target: 'd' },
      { id: 'e4', source: 'c', source_port: 'out', target: 'd' },
    ];

    const laid = autoLayoutGraph(nodes, edges);
    const byId = Object.fromEntries(laid.map((n) => [n.id, n]));

    expect(byId.a.x).toBe(40);
    expect(byId.a.y).toBe(50);
    expect(byId.b.x).toBe(40 + (NODE_W + 84));
    expect(byId.c.x).toBe(40 + (NODE_W + 84));
    expect(byId.b.y).toBe(50);
    expect(byId.c.y).toBe(50 + (NODE_H + 46));
    expect(byId.d.x).toBe(40 + 2 * (NODE_W + 84));
    expect(byId.d.y).toBe(50);
  });

  it('ignores dangling edges and handles cyclic graphs without infinite loops', () => {
    const nodes = [makeNode('x'), makeNode('y')];
    const edges: WorkflowEdge[] = [
      { id: 'e1', source: 'x', source_port: 'out', target: 'y' },
      { id: 'e2', source: 'y', source_port: 'out', target: 'x' },
      { id: 'e3', source: 'missing', source_port: 'out', target: 'x' },
    ];
    const laid = autoLayoutGraph(nodes, edges);
    expect(laid).toHaveLength(2);
    expect(laid[0].x).toBe(40);
    expect(laid[1].x).toBe(40);
    expect(laid[1].y).toBe(50 + (NODE_H + 46));
  });
});

describe('getOutputPortOffset', () => {
  it('returns distinct vertical offsets for condition true/false ports and centered default', () => {
    expect(getOutputPortOffset('condition', 'true')).toEqual({ dx: NODE_W, dy: NODE_H * 0.3 });
    expect(getOutputPortOffset('condition', 'false')).toEqual({ dx: NODE_W, dy: NODE_H * 0.72 });
    expect(getOutputPortOffset('condition', 'out')).toEqual({ dx: NODE_W, dy: NODE_H * 0.5 });
    expect(getOutputPortOffset('task_sync', 'out')).toEqual({ dx: NODE_W, dy: NODE_H * 0.5 });
  });
});

describe('summarizeNodeConfig', () => {
  const drives = { 'drv-1': 'Main Drive' };
  const tasks = { 'task-1': 'Movies' };

  it('formats summaries across trigger, condition, drive, task, and external node kinds', () => {
    expect(summarizeNodeConfig(makeNode('1', 'trigger_manual'), drives, tasks)).toBe(
      '点击运行按钮立即触发'
    );
    expect(
      summarizeNodeConfig(makeNode('2', 'trigger_cron', { cron: '0 4 * * *' }), drives, tasks)
    ).toBe('Cron: 0 4 * * *');
    expect(summarizeNodeConfig(makeNode('2b', 'trigger_cron', {}), drives, tasks)).toBe(
      'Cron: 未设置'
    );
    expect(summarizeNodeConfig(makeNode('3', 'trigger_webhook'), drives, tasks)).toBe(
      'POST /api/workflows/:id/trigger'
    );
    expect(
      summarizeNodeConfig(
        makeNode('4', 'condition', { rule: 'prev_strm_created_gte', threshold: 5 }),
        drives,
        tasks
      )
    ).toBe('新建 STRM >= 5');
    expect(summarizeNodeConfig(makeNode('5', 'delay', { seconds: 12 }), drives, tasks)).toBe(
      '等待 12 秒'
    );
    expect(
      summarizeNodeConfig(makeNode('6', 'drive_pull_tree', { drive_id: 'drv-1' }), drives, tasks)
    ).toBe('网盘: Main Drive');
    expect(
      summarizeNodeConfig(
        makeNode('7', 'task_sync', { task_id: 'task-1', mode: 'incremental_api', dry_run: true }),
        drives,
        tasks
      )
    ).toBe('Movies · 增量 [演练]');
    expect(
      summarizeNodeConfig(
        makeNode('8', 'http_request', { method: 'PUT', url: 'https://hooks.example.com' }),
        drives,
        tasks
      )
    ).toBe('PUT https://hooks.example.com');
    expect(summarizeNodeConfig(makeNode('9', 'unknown_kind'), drives, tasks)).toBe('');
  });
});
