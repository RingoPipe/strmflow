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
    badgeCls: 'bg-emerald-50 text-emerald-700 dark:bg-emerald-950/60 dark:text-emerald-300',
    icon: Play,
    defaultConfig: {},
  },
  {
    kind: 'trigger_cron',
    label: '定时触发 (Cron)',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-teal-500',
    badgeCls: 'bg-teal-50 text-teal-700 dark:bg-teal-950/60 dark:text-teal-300',
    icon: Clock,
    defaultConfig: { cron: '0 3 * * *' },
  },
  {
    kind: 'trigger_webhook',
    label: 'Webhook 接口触发',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-cyan-500',
    badgeCls: 'bg-cyan-50 text-cyan-700 dark:bg-cyan-950/60 dark:text-cyan-300',
    icon: Webhook,
    defaultConfig: {},
  },
  {
    kind: 'trigger_event',
    label: '内部事件触发',
    category: 'trigger',
    categoryLabel: '触发器',
    accent: 'bg-amber-500',
    badgeCls: 'bg-amber-50 text-amber-700 dark:bg-amber-950/60 dark:text-amber-300',
    icon: Zap,
    defaultConfig: { event_type: 'drive_push_completed', drive_id: '', task_id: '' },
  },
  // Control
  {
    kind: 'condition',
    label: '条件分支 (IF)',
    category: 'control',
    categoryLabel: '流程控制',
    accent: 'bg-violet-500',
    badgeCls: 'bg-violet-50 text-violet-700 dark:bg-violet-950/60 dark:text-violet-300',
    icon: GitBranch,
    defaultConfig: { rule: 'prev_has_changes', threshold: 1, keyword: '' },
  },
  {
    kind: 'delay',
    label: '延时等待',
    category: 'control',
    categoryLabel: '流程控制',
    accent: 'bg-purple-500',
    badgeCls: 'bg-purple-50 text-purple-700 dark:bg-purple-950/60 dark:text-purple-300',
    icon: Timer,
    defaultConfig: { seconds: 5 },
  },
  {
    kind: 'merge',
    label: '多路汇合',
    category: 'control',
    categoryLabel: '流程控制',
    accent: 'bg-fuchsia-500',
    badgeCls: 'bg-fuchsia-50 text-fuchsia-700 dark:bg-fuchsia-950/60 dark:text-fuchsia-300',
    icon: GitMerge,
    defaultConfig: {},
  },
  // Core
  {
    kind: 'drive_pull_tree',
    label: '全量拉取目录树',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-blue-600',
    badgeCls: 'bg-blue-50 text-blue-700 dark:bg-blue-950/60 dark:text-blue-300',
    icon: FolderTree,
    defaultConfig: { drive_id: '' },
  },
  {
    kind: 'drive_incremental',
    label: '网盘增量同步',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-blue-500',
    badgeCls: 'bg-blue-50 text-blue-700 dark:bg-blue-950/60 dark:text-blue-300',
    icon: RefreshCw,
    defaultConfig: { drive_id: '', dry_run: false },
  },
  {
    kind: 'drive_dedupe',
    label: '重名一键整合',
    category: 'core',
    categoryLabel: '核心同步',
    accent: 'bg-sky-500',
    badgeCls: 'bg-sky-50 text-sky-700 dark:bg-sky-950/60 dark:text-sky-300',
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
    accent: 'bg-indigo-600',
    badgeCls: 'bg-indigo-50 text-indigo-700 dark:bg-indigo-950/60 dark:text-indigo-300',
    icon: FolderSync,
    defaultConfig: { task_id: '', mode: 'full_tree', dry_run: false },
  },
  // Integrations
  {
    kind: 'rclone_refresh',
    label: 'Rclone 缓存刷新',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-slate-600',
    badgeCls: 'bg-slate-100 text-slate-700 dark:bg-zinc-800 dark:text-zinc-200',
    icon: HardDrive,
    defaultConfig: { path: '' },
  },
  {
    kind: 'emby_refresh',
    label: 'Emby 强制刷新',
    category: 'ext',
    categoryLabel: '联动服务',
    accent: 'bg-green-600',
    badgeCls: 'bg-green-50 text-green-700 dark:bg-green-950/60 dark:text-green-300',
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
    accent: 'bg-rose-500',
    badgeCls: 'bg-rose-50 text-rose-700 dark:bg-rose-950/60 dark:text-rose-300',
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
    accent: 'bg-orange-500',
    badgeCls: 'bg-orange-50 text-orange-700 dark:bg-orange-950/60 dark:text-orange-300',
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
