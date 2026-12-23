import type { WorkflowDefinition } from '../../../types/workflows';
import { uid } from './uid';

export function buildNightlyTreeTemplate(
  driveId: string,
  taskId: string
): Partial<WorkflowDefinition> {
  const n1 = uid('n');
  const n2 = uid('n');
  const n3 = uid('n');
  const n4 = uid('n');
  const n5 = uid('n');
  return {
    name: '每晚定时全量拉树 + 树同步 + 变更通知',
    description: '每天凌晨 03:00 拉取最新目录树，按目录树同步任务，若有变更则推送通知',
    enabled: false,
    nodes: [
      {
        id: n1,
        kind: 'trigger_cron',
        label: '每晚 03:00 定时',
        x: 40,
        y: 120,
        config: { cron: '0 3 * * *' },
        on_error: 'stop',
      },
      {
        id: n2,
        kind: 'drive_pull_tree',
        label: '全量拉取目录树',
        x: 340,
        y: 120,
        config: { drive_id: driveId },
        on_error: 'stop',
      },
      {
        id: n3,
        kind: 'task_sync',
        label: '按目录树同步',
        x: 640,
        y: 120,
        config: { task_id: taskId, mode: 'full_tree', dry_run: false },
        on_error: 'stop',
      },
      {
        id: n4,
        kind: 'condition',
        label: '检查是否有变更',
        x: 940,
        y: 120,
        config: { rule: 'prev_has_changes', threshold: 1 },
        on_error: 'stop',
      },
      {
        id: n5,
        kind: 'notify_message',
        label: '推送同步报告',
        x: 1240,
        y: 60,
        config: { title: '每晚同步完成：{{workflow_name}}', body: '{{summary}}' },
        on_error: 'continue',
      },
    ],
    edges: [
      { id: uid('e'), source: n1, source_port: 'out', target: n2 },
      { id: uid('e'), source: n2, source_port: 'out', target: n3 },
      { id: uid('e'), source: n3, source_port: 'out', target: n4 },
      { id: uid('e'), source: n4, source_port: 'true', target: n5 },
    ],
  };
}
