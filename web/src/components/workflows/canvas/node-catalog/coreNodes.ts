import { FolderSync, FolderTree, Layers, RefreshCw } from 'lucide-react';
import type { NodeMeta } from './types';

export const CORE_NODES: NodeMeta[] = [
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
];
