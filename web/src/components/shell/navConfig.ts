import type React from 'react';
import {
  Bell,
  Clapperboard,
  FolderOpen,
  FolderSync,
  HardDrive,
  History,
  KeyRound,
  LayoutDashboard,
  Server,
  Settings,
  Terminal,
  Tv,
  Workflow,
} from 'lucide-react';
import type { ModuleTabKey } from '../../types/common';

export const MODULE_TAB_LABELS: Record<ModuleTabKey, string> = {
  dashboard: '仪表盘',
  accounts: '账号授权',
  drives: '网盘与目录树',
  files: '文件管理',
  'media-migrate': '媒体迁移',
  tasks: '同步任务',
  workflows: '工作流编排',
  records: '执行记录',
  storage: '挂载与缓存',
  emby: '媒体服务器',
  notify: '消息与 Webhook',
  settings: '系统设置',
  logs: '运行日志',
};

interface NavItem {
  key: ModuleTabKey;
  label: string;
  icon: React.ComponentType<{ className?: string }>;
  badge?: number;
}

export interface NavGroup {
  group: string;
  items: NavItem[];
}

interface NavCounts {
  accounts: number;
  drives: number;
  tasks: number;
  approvals: number;
}

export function buildNavGroups(counts: NavCounts): NavGroup[] {
  return [
    {
      group: '概览',
      items: [{ key: 'dashboard', label: '仪表盘', icon: LayoutDashboard }],
    },
    {
      group: '网盘管理',
      items: [
        { key: 'accounts', label: '账号授权', icon: KeyRound, badge: counts.accounts },
        { key: 'drives', label: '网盘与目录树', icon: HardDrive, badge: counts.drives },
        { key: 'files', label: '文件管理', icon: FolderOpen },
      ],
    },
    {
      group: 'STRM 同步',
      items: [
        { key: 'tasks', label: '同步任务', icon: FolderSync, badge: counts.tasks },
        { key: 'media-migrate', label: '媒体迁移', icon: Clapperboard },
        { key: 'workflows', label: '工作流编排', icon: Workflow },
        {
          key: 'records',
          label: '执行记录',
          icon: History,
          badge: counts.approvals > 0 ? counts.approvals : undefined,
        },
      ],
    },
    {
      group: '服务联动',
      items: [
        { key: 'storage', label: '挂载与缓存', icon: Server },
        { key: 'emby', label: '媒体服务器', icon: Tv },
        { key: 'notify', label: '消息与 Webhook', icon: Bell },
      ],
    },
    {
      group: '系统',
      items: [
        { key: 'settings', label: '系统设置', icon: Settings },
        { key: 'logs', label: '运行日志', icon: Terminal },
      ],
    },
  ];
}

const TAB_TO_GROUP: Record<ModuleTabKey, string> = {
  dashboard: '概览',
  accounts: '网盘管理',
  drives: '网盘管理',
  files: '网盘管理',
  'media-migrate': 'STRM 同步',
  tasks: 'STRM 同步',
  workflows: 'STRM 同步',
  records: 'STRM 同步',
  storage: '服务联动',
  emby: '服务联动',
  notify: '服务联动',
  settings: '系统',
  logs: '系统',
};

export function getActiveNavMeta(tab: ModuleTabKey): { group: string; label: string } {
  return {
    group: TAB_TO_GROUP[tab],
    label: MODULE_TAB_LABELS[tab],
  };
}
