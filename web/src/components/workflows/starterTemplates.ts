import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import type { WorkflowDefinition } from '../../types/workflows';

export function uid(prefix: string): string {
  return `${prefix}_${Math.random().toString(36).slice(2, 9)}`;
}

export type StarterTemplateKey = 'nightly_tree' | 'webhook_dedupe' | 'push_chain';

export function buildStarterTemplate(
  tplKey: StarterTemplateKey,
  drives: DriveRecord[],
  tasks: SyncTask[]
): Partial<WorkflowDefinition> {
  const driveId = drives[0]?.drive_id || '';
  const taskId = tasks[0]?.id || '';
  if (tplKey === 'nightly_tree') {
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
  if (tplKey === 'webhook_dedupe') {
    const n1 = uid('n');
    const n2 = uid('n');
    const n3 = uid('n');
    const n4 = uid('n');
    return {
      name: 'Webhook 触发重名体检与通知',
      description: '外部接口触发一键整合预览（Dry-Run），若发现重名或空项自动推送告警',
      enabled: true,
      nodes: [
        {
          id: n1,
          kind: 'trigger_webhook',
          label: '外部接口触发',
          x: 40,
          y: 110,
          config: {},
          on_error: 'stop',
        },
        {
          id: n2,
          kind: 'drive_dedupe',
          label: '重名与空项预览',
          x: 340,
          y: 110,
          config: {
            drive_id: driveId,
            dry_run: true,
            path_prefix: '',
            merge_duplicate_dirs: true,
            dedupe_identical_files: true,
            size_mismatch_policy: 'keep_largest',
            clean_zero_byte_files: true,
            clean_empty_dirs: true,
          },
          on_error: 'stop',
        },
        {
          id: n3,
          kind: 'condition',
          label: '存在重名/空项？',
          x: 640,
          y: 110,
          config: { rule: 'prev_dedupe_found', threshold: 1 },
          on_error: 'stop',
        },
        {
          id: n4,
          kind: 'notify_message',
          label: '发送体检提醒',
          x: 940,
          y: 60,
          config: { title: '网盘重名体检提醒', body: '{{summary}}' },
          on_error: 'continue',
        },
      ],
      edges: [
        { id: uid('e'), source: n1, source_port: 'out', target: n2 },
        { id: uid('e'), source: n2, source_port: 'out', target: n3 },
        { id: uid('e'), source: n3, source_port: 'true', target: n4 },
      ],
    };
  }
  const n1 = uid('n');
  const n2 = uid('n');
  const n3 = uid('n');
  const n4 = uid('n');
  const n5 = uid('n');
  return {
    name: 'Push 变更后并行刷新与通知',
    description: '收到网盘 Push 增量完成后延迟 3 秒，并行执行 Rclone 刷新与消息通知再汇合',
    enabled: false,
    nodes: [
      {
        id: n1,
        kind: 'trigger_event',
        label: 'Push 变更完成',
        x: 40,
        y: 120,
        config: { event_type: 'drive_push_completed', drive_id: driveId, task_id: '' },
        on_error: 'stop',
      },
      {
        id: n2,
        kind: 'delay',
        label: '等待挂载稳定 3s',
        x: 330,
        y: 120,
        config: { seconds: 3 },
        on_error: 'stop',
      },
      {
        id: n3,
        kind: 'rclone_refresh',
        label: '刷新 Rclone 缓存',
        x: 620,
        y: 50,
        config: { path: '' },
        on_error: 'continue',
      },
      {
        id: n4,
        kind: 'notify_message',
        label: '发送完成通知',
        x: 620,
        y: 190,
        config: { title: 'Push 联动作业完成', body: '{{summary}}' },
        on_error: 'continue',
      },
      {
        id: n5,
        kind: 'merge',
        label: '分支汇合',
        x: 920,
        y: 120,
        config: {},
        on_error: 'stop',
      },
    ],
    edges: [
      { id: uid('e'), source: n1, source_port: 'out', target: n2 },
      { id: uid('e'), source: n2, source_port: 'out', target: n3 },
      { id: uid('e'), source: n2, source_port: 'out', target: n4 },
      { id: uid('e'), source: n3, source_port: 'out', target: n5 },
      { id: uid('e'), source: n4, source_port: 'out', target: n5 },
    ],
  };
}
