import React from 'react';
import {
  Bell,
  Clock,
  FolderSync,
  FolderTree,
  GitBranch,
  GitMerge,
  Globe,
  HardDrive,
  Layers,
  Play,
  RefreshCw,
  Timer,
  Tv,
  Webhook,
  Zap,
} from 'lucide-react';
import { NODE_H, NODE_W } from '../../../utils/workflowHelpers';

export { NODE_H, NODE_W };

export interface NodeMeta {
  kind: string;
  label: string;
  category: 'trigger' | 'control' | 'core' | 'ext';
  categoryLabel: string;
  accent: string;
  badgeCls: string;
  icon: React.ComponentType<{ className?: string }>;
  defaultConfig: Record<string, unknown>;
}

export const WORKFLOW_NODE_CATALOG: NodeMeta[] = [
  // Triggers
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
  // Control
  {
    kind: 'condition',
    label: '条件分支 (IF)',
    category: 'control',
    categoryLabel: '流程控制',
    accent: 'bg-amber-500',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: GitBranch,
    defaultConfig: { rule: 'prev_has_changes', threshold: 1, keyword: '' },
  },
  {
    kind: 'delay',
    label: '延时等待',
    category: 'control',
    categoryLabel: '流程控制',
    accent: 'bg-amber-500',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: Timer,
    defaultConfig: { seconds: 5 },
  },
  {
    kind: 'merge',
    label: '多路汇合',
    category: 'control',
    categoryLabel: '流程控制',
    accent: 'bg-amber-500',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: GitMerge,
    defaultConfig: {},
  },
  // Core
  {
    kind: 'drive_pull_tree',
    label: '全量拉取目录树',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-surface-accent',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: FolderTree,
    defaultConfig: { drive_id: '' },
  },
  {
    kind: 'drive_incremental',
    label: '网盘增量同步',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-surface-accent',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: RefreshCw,
    defaultConfig: { drive_id: '', dry_run: false },
  },
  {
    kind: 'drive_dedupe',
    label: '重名一键整合',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-surface-accent',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: Layers,
    defaultConfig: {
      drive_id: '',
      dry_run: true,
      path_prefix: '',
      merge_duplicate_dirs: true,
      dedupe_identical_files: true,
      size_mismatch_policy: 'keep_largest',
      clean_zero_byte_files: true,
      clean_empty_dirs: true,
    },
  },
  {
    kind: 'task_sync',
    label: '执行同步任务',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-surface-accent',
    badgeCls: 'bg-surface-subtle text-ink-secondary',
    icon: FolderSync,
    defaultConfig: { task_id: '', mode: 'full_tree', dry_run: false },
  },
  // Integrations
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

export function getNodeMeta(kind: string): NodeMeta {
  return WORKFLOW_NODE_CATALOG.find((m) => m.kind === kind) || WORKFLOW_NODE_CATALOG[0];
}

export function isTriggerNode(kind: string): boolean {
  return kind.startsWith('trigger_');
}
