import type { WorkflowDefinition } from '../../../types/workflows';
import { uid } from './uid';

export function buildPushChainTemplate(driveId: string): Partial<WorkflowDefinition> {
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
