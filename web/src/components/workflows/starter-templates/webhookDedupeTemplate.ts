import type { WorkflowDefinition } from '../../../types/workflows';
import { uid } from './uid';

export function buildWebhookDedupeTemplate(driveId: string): Partial<WorkflowDefinition> {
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
