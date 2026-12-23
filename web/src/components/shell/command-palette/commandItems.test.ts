import { describe, expect, it, vi } from 'vitest';
import { buildCommandItems, filterCommandItems } from './commandItems';

describe('commandItems', () => {
  it('builds navigation, quick approval, and theme commands with active badges', () => {
    const onNavigate = vi.fn();
    const onSelectTheme = vi.fn();
    const onSelectSystemTheme = vi.fn();
    const onOpenApprovalsModal = vi.fn();

    const items = buildCommandItems({
      activeTab: 'tasks',
      theme: 'carbon-dark',
      themeMode: 'fixed',
      approvalCount: 2,
      onNavigate,
      onSelectTheme,
      onSelectSystemTheme,
      onOpenApprovalsModal,
    });

    const tasksItem = items.find((item) => item.id === 'nav:tasks');
    expect(tasksItem?.badge).toBe('当前');
    tasksItem?.run();
    expect(onNavigate).toHaveBeenCalledWith('tasks');

    const approvalItem = items.find((item) => item.id === 'action:approvals');
    expect(approvalItem?.label).toBe('查看防炸库熔断审批 (2)');
    approvalItem?.run();
    expect(onOpenApprovalsModal).toHaveBeenCalledTimes(1);

    const systemThemeItem = items.find((item) => item.id === 'theme:system');
    expect(systemThemeItem?.badge).toBeUndefined();
    systemThemeItem?.run();
    expect(onSelectSystemTheme).toHaveBeenCalledTimes(1);

    const darkThemeItem = items.find((item) => item.id === 'theme:carbon-dark');
    expect(darkThemeItem?.badge).toBe('使用中');
    darkThemeItem?.run();
    expect(onSelectTheme).toHaveBeenCalledWith('carbon-dark');
  });

  it('marks system theme active when themeMode is system and omits approvals when count is 0', () => {
    const items = buildCommandItems({
      activeTab: 'dashboard',
      theme: 'fog-light',
      themeMode: 'system',
      approvalCount: 0,
      onNavigate: vi.fn(),
      onSelectTheme: vi.fn(),
      onSelectSystemTheme: vi.fn(),
      onOpenApprovalsModal: vi.fn(),
    });

    expect(items.some((item) => item.id === 'action:approvals')).toBe(false);
    expect(items.find((item) => item.id === 'theme:system')?.badge).toBe('使用中');
    expect(items.find((item) => item.id === 'theme:fog-light')?.badge).toBeUndefined();
  });

  it('filters commands by trimmed case-insensitive label or keywords', () => {
    const items = buildCommandItems({
      activeTab: 'dashboard',
      theme: 'fog-light',
      approvalCount: 1,
      onNavigate: vi.fn(),
      onSelectTheme: vi.fn(),
      onOpenApprovalsModal: vi.fn(),
    });

    expect(filterCommandItems(items, '   ')).toBe(items);
    expect(filterCommandItems(items, 'APPROVAL').map((item) => item.id)).toEqual([
      'action:approvals',
    ]);
    expect(filterCommandItems(items, 'carbon-dark').map((item) => item.id)).toEqual([
      'theme:carbon-dark',
    ]);
    expect(filterCommandItems(items, 'nonexistent-query')).toEqual([]);
  });
});
