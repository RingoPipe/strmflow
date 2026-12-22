import type { WorkflowEdge, WorkflowNode } from '../types/workflows';

export const NODE_W = 228;
export const NODE_H = 76;

export function autoLayoutGraph(nodes: WorkflowNode[], edges: WorkflowEdge[]): WorkflowNode[] {
  if (nodes.length === 0) return nodes;
  const inDeg: Record<string, number> = {};
  const adj: Record<string, string[]> = {};
  for (const n of nodes) {
    inDeg[n.id] = 0;
    adj[n.id] = [];
  }
  for (const e of edges) {
    if (adj[e.source] && inDeg[e.target] !== undefined) {
      adj[e.source].push(e.target);
      inDeg[e.target]++;
    }
  }
  const layer: Record<string, number> = {};
  const q: string[] = nodes.filter((n) => inDeg[n.id] === 0).map((n) => n.id);
  for (const id of q) layer[id] = 0;
  let head = 0;
  while (head < q.length) {
    const u = q[head++];
    for (const v of adj[u] || []) {
      layer[v] = Math.max(layer[v] ?? 0, (layer[u] ?? 0) + 1);
      inDeg[v]--;
      if (inDeg[v] <= 0) q.push(v);
    }
  }
  const buckets: Record<number, WorkflowNode[]> = {};
  for (const n of nodes) {
    const l = layer[n.id] ?? 0;
    if (!buckets[l]) buckets[l] = [];
    buckets[l].push(n);
  }
  const pos: Record<string, { x: number; y: number }> = {};
  for (const [lStr, group] of Object.entries(buckets)) {
    const l = Number(lStr);
    group.forEach((n, idx) => {
      pos[n.id] = {
        x: 40 + l * (NODE_W + 84),
        y: 50 + idx * (NODE_H + 46),
      };
    });
  }
  return nodes.map((n) => (pos[n.id] ? { ...n, x: pos[n.id].x, y: pos[n.id].y } : n));
}

export function getOutputPortOffset(kind: string, port: string): { dx: number; dy: number } {
  if (kind === 'condition') {
    if (port === 'true') return { dx: NODE_W, dy: NODE_H * 0.3 };
    if (port === 'false') return { dx: NODE_W, dy: NODE_H * 0.72 };
  }
  return { dx: NODE_W, dy: NODE_H * 0.5 };
}

export function summarizeNodeConfig(
  n: WorkflowNode,
  driveNameById: Record<string, string>,
  taskNameById: Record<string, string>
): string {
  const c = n.config || {};
  switch (n.kind) {
    case 'trigger_manual':
      return '点击运行按钮立即触发';
    case 'trigger_cron':
      return `Cron: ${c.cron || '未设置'}`;
    case 'trigger_webhook':
      return 'POST /api/workflows/:id/trigger';
    case 'trigger_event':
      return `事件: ${c.event_type || 'drive_push_completed'}`;
    case 'condition': {
      const ruleMap: Record<string, string> = {
        prev_has_changes: '上游存在变更',
        prev_strm_created_gte: `新建 STRM >= ${c.threshold ?? 1}`,
        prev_errors_empty: '上游全部成功',
        prev_dedupe_found: `检测到重名/空项 >= ${c.threshold ?? 1}`,
        payload_contains: `入参含 "${c.keyword || ''}"`,
        always_true: '恒为 True',
        always_false: '恒为 False',
      };
      return ruleMap[c.rule] || c.rule || '条件判断';
    }
    case 'delay':
      return `等待 ${c.seconds ?? 5} 秒`;
    case 'merge':
      return '等待上游并行分支汇合';
    case 'drive_pull_tree':
      return c.drive_id ? `网盘: ${driveNameById[c.drive_id] || c.drive_id}` : '请选择网盘';
    case 'drive_incremental':
      return `${c.drive_id ? driveNameById[c.drive_id] || c.drive_id : '未选网盘'}${c.dry_run ? ' [演练]' : ''}`;
    case 'drive_dedupe':
      return `${c.drive_id ? driveNameById[c.drive_id] || c.drive_id : '未选网盘'} · ${c.dry_run ? '预览' : '执行'}`;
    case 'task_sync': {
      const mLabel =
        c.mode === 'full_local' ? '扫本地' : c.mode === 'incremental_api' ? '增量' : '树同步';
      return `${c.task_id ? taskNameById[c.task_id] || c.task_id : '未选任务'} · ${mLabel}${c.dry_run ? ' [演练]' : ''}`;
    }
    case 'rclone_refresh':
      return c.path ? `目录: ${c.path}` : '全盘缓存刷新';
    case 'emby_refresh':
      return c.target_path ? `路径: ${c.target_path}` : '未填路径';
    case 'notify_message':
      return c.title || '发送消息通知';
    case 'http_request':
      return c.url ? `${c.method || 'POST'} ${c.url}` : '未填 URL';
    default:
      return '';
  }
}
