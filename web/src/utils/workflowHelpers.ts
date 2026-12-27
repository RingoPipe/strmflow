import type { WorkflowEdge, WorkflowNode } from '../types/workflows';

export const NODE_W = 228;
export const NODE_H = 76;

export function autoLayoutGraph(nodes: WorkflowNode[], edges: WorkflowEdge[]): WorkflowNode[] {
  if (nodes.length === 0) return nodes;
  const inDeg = new Map<string, number>();
  const adj = new Map<string, string[]>();
  for (const n of nodes) {
    inDeg.set(n.id, 0);
    adj.set(n.id, []);
  }
  for (const e of edges) {
    const targets = adj.get(e.source);
    const targetDeg = inDeg.get(e.target);
    if (targets && targetDeg !== undefined) {
      targets.push(e.target);
      inDeg.set(e.target, targetDeg + 1);
    }
  }
  const layer = new Map<string, number>();
  const q: string[] = [];
  for (const [id, deg] of inDeg) {
    if (deg === 0) {
      q.push(id);
      layer.set(id, 0);
    }
  }
  let head = 0;
  while (head < q.length) {
    const u = q[head++];
    const uLayer = layer.get(u) ?? 0;
    for (const v of adj.get(u) ?? []) {
      layer.set(v, Math.max(layer.get(v) ?? 0, uLayer + 1));
      const nextDeg = (inDeg.get(v) ?? 0) - 1;
      inDeg.set(v, nextDeg);
      if (nextDeg === 0) q.push(v);
    }
  }
  const buckets = new Map<number, WorkflowNode[]>();
  for (const n of nodes) {
    const l = layer.get(n.id) ?? 0;
    const group = buckets.get(l);
    if (group) {
      group.push(n);
    } else {
      buckets.set(l, [n]);
    }
  }
  const pos = new Map<string, { x: number; y: number }>();
  for (const [l, group] of buckets) {
    group.forEach((n, idx) => {
      pos.set(n.id, {
        x: 40 + l * (NODE_W + 84),
        y: 50 + idx * (NODE_H + 46),
      });
    });
  }
  return nodes.map((n) => {
    const coord = pos.get(n.id) ?? { x: 40, y: 50 };
    return { ...n, x: coord.x, y: coord.y };
  });
}

export function getOutputPortOffset(kind: string, port: string): { dx: number; dy: number } {
  if (kind === 'condition') {
    if (port === 'true') return { dx: NODE_W, dy: NODE_H * 0.3 };
    if (port === 'false') return { dx: NODE_W, dy: NODE_H * 0.72 };
  }
  return { dx: NODE_W, dy: NODE_H * 0.5 };
}

function lookupOwnLabel(map: Record<string, string>, key: string): string {
  return Object.prototype.hasOwnProperty.call(map, key) && map[key] ? map[key] : key;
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
      const threshold =
        typeof c.threshold === 'number' && Number.isFinite(c.threshold) ? c.threshold : 1;
      const ruleMap: Record<string, string> = {
        prev_has_changes: '上游存在变更',
        prev_strm_created_gte: `新建 STRM >= ${threshold}`,
        prev_errors_empty: '上游全部成功',
        prev_dedupe_found: `检测到重名/空项 >= ${threshold}`,
        payload_contains: `入参含 "${c.keyword || ''}"`,
        always_true: '恒为 True',
        always_false: '恒为 False',
      };
      const rule = typeof c.rule === 'string' ? c.rule : '';
      return Object.prototype.hasOwnProperty.call(ruleMap, rule)
        ? ruleMap[rule]
        : rule || '条件判断';
    }
    case 'delay': {
      const seconds =
        typeof c.seconds === 'number' && Number.isFinite(c.seconds) && c.seconds >= 0
          ? c.seconds
          : 5;
      return `等待 ${seconds} 秒`;
    }
    case 'merge':
      return '等待上游并行分支汇合';
    case 'drive_pull_tree':
      return c.drive_id ? `网盘: ${lookupOwnLabel(driveNameById, c.drive_id)}` : '请选择网盘';
    case 'drive_incremental':
      return `${c.drive_id ? lookupOwnLabel(driveNameById, c.drive_id) : '未选网盘'}${c.dry_run ? ' [演练]' : ''}`;
    case 'drive_dedupe':
      return `${c.drive_id ? lookupOwnLabel(driveNameById, c.drive_id) : '未选网盘'} · ${c.dry_run ? '预览' : '执行'}`;
    case 'task_sync': {
      const mLabel =
        c.mode === 'full_local' ? '扫本地' : c.mode === 'incremental_api' ? '增量' : '树同步';
      return `${c.task_id ? lookupOwnLabel(taskNameById, c.task_id) : '未选任务'} · ${mLabel}${c.dry_run ? ' [演练]' : ''}`;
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
