import { describe, expect, it } from 'vitest';
import type { ModuleTabKey } from '../../types/common';
import { MODULE_TAB_LABELS, buildNavGroups, getActiveNavMeta } from './navConfig';

const ALL_TABS: ModuleTabKey[] = [
  'dashboard',
  'accounts',
  'drives',
  'files',
  'media-migrate',
  'tasks',
  'workflows',
  'records',
  'storage',
  'emby',
  'notify',
  'settings',
  'logs',
];

describe('navConfig', () => {
  it('maintains complete, unique, and consistent navigation metadata across all module tabs', () => {
    const groups = buildNavGroups({ accounts: 3, drives: 2, tasks: 5, approvals: 1 });
    expect(groups).toHaveLength(5);

    const flatItems = groups.flatMap((g) => g.items.map((item) => ({ ...item, group: g.group })));
    const keys = flatItems.map((i) => i.key);

    // Every ModuleTabKey appears exactly once
    expect(keys).toHaveLength(ALL_TABS.length);
    expect(new Set(keys)).toEqual(new Set(ALL_TABS));
    expect(Object.keys(MODULE_TAB_LABELS).sort()).toEqual([...ALL_TABS].sort());

    for (const item of flatItems) {
      expect(item.label).toBe(MODULE_TAB_LABELS[item.key]);
      expect(item.icon).toBeTruthy();
      expect(getActiveNavMeta(item.key)).toEqual({
        group: item.group,
        label: item.label,
      });
    }
  });

  it('maps badge counts accurately and omits records badge when approvals is zero', () => {
    const withApprovals = buildNavGroups({ accounts: 4, drives: 7, tasks: 9, approvals: 2 });
    const withApprovalsByKey = new Map(
      withApprovals.flatMap((g) => g.items).map((item) => [item.key, item])
    );

    expect(withApprovalsByKey.get('accounts')?.badge).toBe(4);
    expect(withApprovalsByKey.get('drives')?.badge).toBe(7);
    expect(withApprovalsByKey.get('tasks')?.badge).toBe(9);
    expect(withApprovalsByKey.get('records')?.badge).toBe(2);
    expect(withApprovalsByKey.get('dashboard')?.badge).toBeUndefined();
    expect(withApprovalsByKey.get('settings')?.badge).toBeUndefined();

    const withoutApprovals = buildNavGroups({ accounts: 0, drives: 0, tasks: 0, approvals: 0 });
    const withoutApprovalsByKey = new Map(
      withoutApprovals.flatMap((g) => g.items).map((item) => [item.key, item])
    );

    expect(withoutApprovalsByKey.get('accounts')?.badge).toBe(0);
    expect(withoutApprovalsByKey.get('drives')?.badge).toBe(0);
    expect(withoutApprovalsByKey.get('tasks')?.badge).toBe(0);
    expect(withoutApprovalsByKey.get('records')?.badge).toBeUndefined();
  });
});
