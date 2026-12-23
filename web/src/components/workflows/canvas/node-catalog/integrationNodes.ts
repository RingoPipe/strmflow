import { Bell, Globe, HardDrive, Tv } from 'lucide-react';
import type { NodeMeta } from './types';

export const INTEGRATION_NODES: NodeMeta[] = [
  {
    kind: 'rclone_refresh',
    label: 'Rclone 缓存刷新',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-teal-600',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: HardDrive,
    defaultConfig: { path: '' },
  },
  {
    kind: 'emby_refresh',
    label: 'Emby 强制刷新',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-teal-600',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: Tv,
    defaultConfig: {
      server_id: '',
      target_path: '',
      replace_all_metadata: false,
      replace_all_images: false,
    },
  },
  {
    kind: 'notify_message',
    label: '发送消息通知',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-teal-600',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: Bell,
    defaultConfig: {
      title: 'StrmFlow 工作流：{{workflow_name}}',
      body: '触发：{{trigger_source}} | 摘要：{{summary}}',
    },
  },
  {
    kind: 'http_request',
    label: '自定义 HTTP 请求',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-teal-600',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: Globe,
    defaultConfig: { method: 'POST', url: '', body: '{"workflow":"{{workflow_name}}"}' },
  },
];
