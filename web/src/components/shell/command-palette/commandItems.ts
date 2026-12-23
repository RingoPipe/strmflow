import type { ModuleTabKey } from '../../../types/common';
import { THEME_PRESETS, type ThemeId, type ThemeMode } from '../../../hooks/useTheme';
import { buildNavGroups } from '../navConfig';

export interface CommandItem {
  id: string;
  group: string;
  label: string;
  keywords: string;
  badge?: string;
  run: () => void;
}

export interface BuildCommandItemsOptions {
  activeTab: ModuleTabKey;
  theme: ThemeId;
  themeMode?: ThemeMode;
  approvalCount: number;
  onNavigate: (tab: ModuleTabKey) => void;
  onSelectTheme: (theme: ThemeId) => void;
  onSelectSystemTheme?: () => void;
  onOpenApprovalsModal: () => void;
}

export function buildCommandItems({
  activeTab,
  theme,
  themeMode,
  approvalCount,
  onNavigate,
  onSelectTheme,
  onSelectSystemTheme,
  onOpenApprovalsModal,
}: BuildCommandItemsOptions): CommandItem[] {
  const groups = buildNavGroups({ accounts: 0, drives: 0, tasks: 0, approvals: approvalCount });
  const navCommands: CommandItem[] = groups.flatMap((grp) =>
    grp.items.map((item) => ({
      id: `nav:${item.key}`,
      group: grp.group,
      label: item.label,
      keywords: `${grp.group} ${item.label} ${item.key}`.toLowerCase(),
      badge: item.key === activeTab ? '当前' : undefined,
      run: () => onNavigate(item.key),
    }))
  );

  const systemThemeCommands: CommandItem[] = onSelectSystemTheme
    ? [
        {
          id: 'theme:system',
          group: '主题配色',
          label: '切换主题：跟随系统（自动日间/夜间）',
          keywords: '主题 theme 跟随系统 自动 system auto 日间 夜间',
          badge: themeMode === 'system' ? '使用中' : undefined,
          run: onSelectSystemTheme,
        },
      ]
    : [];

  const themeCommands: CommandItem[] = [
    ...systemThemeCommands,
    ...THEME_PRESETS.map((preset) => ({
      id: `theme:${preset.id}`,
      group: '主题配色',
      label: `切换主题：${preset.name}`,
      keywords:
        `主题 theme ${preset.name} ${preset.id} ${preset.isDark ? '暗色 dark' : '浅色 light'}`.toLowerCase(),
      badge: themeMode !== 'system' && preset.id === theme ? '使用中' : undefined,
      run: () => onSelectTheme(preset.id),
    })),
  ];

  const quickCommands: CommandItem[] =
    approvalCount > 0
      ? [
          {
            id: 'action:approvals',
            group: '快捷处理',
            label: `查看防炸库熔断审批 (${approvalCount})`,
            keywords: '熔断 审批 删除 approval',
            run: onOpenApprovalsModal,
          },
        ]
      : [];

  return [...navCommands, ...quickCommands, ...themeCommands];
}

export function filterCommandItems(commands: CommandItem[], query: string): CommandItem[] {
  const kw = query.trim().toLowerCase();
  if (!kw) return commands;
  return commands.filter(
    (item) => item.label.toLowerCase().includes(kw) || item.keywords.includes(kw)
  );
}
