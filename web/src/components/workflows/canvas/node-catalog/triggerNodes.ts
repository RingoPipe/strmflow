import { Clock, Play, Webhook, Zap } from 'lucide-react';
import type { NodeMeta } from './types';

export const TRIGGER_NODES: NodeMeta[] = [
  {
    kind: 'trigger_manual',
    label: '手动触发',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-emerald-500',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: Play,
    defaultConfig: {},
  },
  {
    kind: 'trigger_cron',
    label: '定时触发 (Cron)',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-emerald-500',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: Clock,
    defaultConfig: { cron: '0 3 * * *' },
  },
  {
    kind: 'trigger_webhook',
    label: 'Webhook 接口触发',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-emerald-500',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: Webhook,
    defaultConfig: {},
  },
  {
    kind: 'trigger_event',
    label: '内部事件触发',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-emerald-500',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: Zap,
    defaultConfig: { event_type: 'drive_push_completed', drive_id: '', task_id: '' },
  },
];
