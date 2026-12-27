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

  it('handles prototype-property node IDs and self-loops without collisions', () => {
    const nodes = [makeNode('constructor'), makeNode('toString'), makeNode('__proto__')];
    const edges: WorkflowEdge[] = [
      { id: 'e1', source: 'constructor', source_port: 'out', target: 'toString' },
      { id: 'e2', source: '__proto__', source_port: 'out', target: '__proto__' },
    ];
    const laid = autoLayoutGraph(nodes, edges);
    const byId = new Map(laid.map((n) => [n.id, n]));

    expect(byId.get('constructor')?.x).toBe(40);
    expect(byId.get('toString')?.x).toBe(40 + (NODE_W + 84));
    expect(byId.get('__proto__')?.x).toBe(40);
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

  it('covers remaining node kinds, condition rules, and missing config fallbacks', () => {
    expect(summarizeNodeConfig(makeNode('e1', 'trigger_event', {}), drives, tasks)).toBe(
      '事件: drive_push_completed'
    );
    expect(
      summarizeNodeConfig(
        makeNode('e2', 'trigger_event', { event_type: 'task_finished' }),
        drives,
        tasks
      )
    ).toBe('事件: task_finished');

    expect(
      summarizeNodeConfig(makeNode('c1', 'condition', { rule: 'prev_has_changes' }), drives, tasks)
    ).toBe('上游存在变更');
    expect(
      summarizeNodeConfig(
        makeNode('c2', 'condition', { rule: 'prev_strm_created_gte' }),
        drives,
        tasks
      )
    ).toBe('新建 STRM >= 1');
    expect(
      summarizeNodeConfig(makeNode('c3', 'condition', { rule: 'prev_errors_empty' }), drives, tasks)
    ).toBe('上游全部成功');
    expect(
      summarizeNodeConfig(
        makeNode('c4', 'condition', { rule: 'prev_dedupe_found', threshold: 3 }),
        drives,
        tasks
      )
    ).toBe('检测到重名/空项 >= 3');
    expect(
      summarizeNodeConfig(makeNode('c5', 'condition', { rule: 'prev_dedupe_found' }), drives, tasks)
    ).toBe('检测到重名/空项 >= 1');
    expect(
      summarizeNodeConfig(
        makeNode('c6', 'condition', { rule: 'payload_contains', keyword: 'anime' }),
        drives,
        tasks
      )
    ).toBe('入参含 "anime"');
    expect(
      summarizeNodeConfig(makeNode('c7', 'condition', { rule: 'payload_contains' }), drives, tasks)
    ).toBe('入参含 ""');
    expect(
      summarizeNodeConfig(makeNode('c8', 'condition', { rule: 'always_true' }), drives, tasks)
    ).toBe('恒为 True');
    expect(
      summarizeNodeConfig(makeNode('c9', 'condition', { rule: 'always_false' }), drives, tasks)
    ).toBe('恒为 False');
    expect(
      summarizeNodeConfig(makeNode('c10', 'condition', { rule: 'custom_rule' }), drives, tasks)
    ).toBe('custom_rule');
    expect(summarizeNodeConfig(makeNode('c11', 'condition', {}), drives, tasks)).toBe('条件判断');

    expect(summarizeNodeConfig(makeNode('d1', 'delay', {}), drives, tasks)).toBe('等待 5 秒');
    expect(summarizeNodeConfig(makeNode('m1', 'merge', {}), drives, tasks)).toBe(
      '等待上游并行分支汇合'
    );

    expect(
      summarizeNodeConfig(
        makeNode('dp1', 'drive_pull_tree', { drive_id: 'drv-raw' }),
        drives,
        tasks
      )
    ).toBe('网盘: drv-raw');
    expect(summarizeNodeConfig(makeNode('dp2', 'drive_pull_tree', {}), drives, tasks)).toBe(
      '请选择网盘'
    );

    expect(
      summarizeNodeConfig(
        makeNode('di1', 'drive_incremental', { drive_id: 'drv-1', dry_run: true }),
        drives,
        tasks
      )
    ).toBe('Main Drive [演练]');
    expect(
      summarizeNodeConfig(
        makeNode('di2', 'drive_incremental', { drive_id: 'drv-2', dry_run: false }),
        drives,
        tasks
      )
    ).toBe('drv-2');
    expect(summarizeNodeConfig(makeNode('di3', 'drive_incremental', {}), drives, tasks)).toBe(
      '未选网盘'
    );

    expect(
      summarizeNodeConfig(
        makeNode('dd1', 'drive_dedupe', { drive_id: 'drv-1', dry_run: true }),
        drives,
        tasks
      )
    ).toBe('Main Drive · 预览');
    expect(
      summarizeNodeConfig(
        makeNode('dd2', 'drive_dedupe', { drive_id: 'drv-2', dry_run: false }),
        drives,
        tasks
      )
    ).toBe('drv-2 · 执行');
    expect(summarizeNodeConfig(makeNode('dd3', 'drive_dedupe', {}), drives, tasks)).toBe(
      '未选网盘 · 执行'
    );

    expect(
      summarizeNodeConfig(
        makeNode('ts1', 'task_sync', { task_id: 'task-2', mode: 'full_local', dry_run: false }),
        drives,
        tasks
      )
    ).toBe('task-2 · 扫本地');
    expect(summarizeNodeConfig(makeNode('ts2', 'task_sync', {}), drives, tasks)).toBe(
      '未选任务 · 树同步'
    );

    expect(
      summarizeNodeConfig(makeNode('rc1', 'rclone_refresh', { path: '/Movies' }), drives, tasks)
    ).toBe('目录: /Movies');
    expect(summarizeNodeConfig(makeNode('rc2', 'rclone_refresh', {}), drives, tasks)).toBe(
      '全盘缓存刷新'
    );

    expect(
      summarizeNodeConfig(makeNode('em1', 'emby_refresh', { target_path: '/TV' }), drives, tasks)
    ).toBe('路径: /TV');
    expect(summarizeNodeConfig(makeNode('em2', 'emby_refresh', {}), drives, tasks)).toBe(
      '未填路径'
    );

    expect(
      summarizeNodeConfig(makeNode('nm1', 'notify_message', { title: 'Sync Done' }), drives, tasks)
    ).toBe('Sync Done');
    expect(summarizeNodeConfig(makeNode('nm2', 'notify_message', {}), drives, tasks)).toBe(
      '发送消息通知'
    );

    expect(
      summarizeNodeConfig(
        makeNode('hr1', 'http_request', { url: 'https://hooks.example.com' }),
        drives,
        tasks
      )
    ).toBe('POST https://hooks.example.com');
    expect(summarizeNodeConfig(makeNode('hr2', 'http_request', {}), drives, tasks)).toBe(
      '未填 URL'
    );

    const noConfigNode = {
      ...makeNode('nc1', 'delay'),
      config: undefined as unknown as Record<string, unknown>,
    };
    expect(summarizeNodeConfig(noConfigNode, drives, tasks)).toBe('等待 5 秒');

    expect(
      summarizeNodeConfig(makeNode('proto1', 'condition', { rule: 'toString' }), drives, tasks)
    ).toBe('toString');
    expect(summarizeNodeConfig(makeNode('proto2', 'condition', { rule: 123 }), drives, tasks)).toBe(
      '条件判断'
    );
    expect(
      summarizeNodeConfig(
        makeNode('proto3', 'drive_pull_tree', { drive_id: 'constructor' }),
        drives,
        tasks
      )
    ).toBe('网盘: constructor');
    expect(
      summarizeNodeConfig(makeNode('proto4', 'task_sync', { task_id: 'toString' }), drives, tasks)
    ).toBe('toString · 树同步');

    expect(
      summarizeNodeConfig(
        makeNode('nan1', 'condition', { rule: 'prev_strm_created_gte', threshold: Number.NaN }),
        drives,
        tasks
      )
    ).toBe('新建 STRM >= 1');
    expect(
      summarizeNodeConfig(makeNode('nan2', 'delay', { seconds: Number.NaN }), drives, tasks)
    ).toBe('等待 5 秒');
    expect(summarizeNodeConfig(makeNode('neg1', 'delay', { seconds: -10 }), drives, tasks)).toBe(
      '等待 5 秒'
    );
  });
});
