import { GitBranch, GitMerge, Timer } from 'lucide-react';
import type { NodeMeta } from './types';

export const CONTROL_NODES: NodeMeta[] = [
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
];
