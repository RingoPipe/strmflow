import { act, renderHook } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { makeAccount, makePool } from '../../test/fixtures';
import type { AccountPool, GoogleAccount } from '../../types/accounts';
import { useAccountListState } from './useAccountListState';

function makeSa(index: number, overrides: Partial<GoogleAccount> = {}): GoogleAccount {
  const num = String(index).padStart(2, '0');
  return makeAccount({
    id: `sa-${index}`,
    name: `sf-sa-${num}`,
    email: `sf-sa-${num}@proj-${index % 2 === 0 ? 'even' : 'odd'}.iam.gserviceaccount.com`,
    auth_type: 'service_account',
    sa_project_id: `proj-${index % 2 === 0 ? 'even' : 'odd'}`,
    ...overrides,
  });
}

describe('useAccountListState', () => {
  it('computes initial counts, defaults, and pagination slices', () => {
    const accounts: GoogleAccount[] = [
      makeAccount({ id: 'oauth-1', name: 'Main OAuth', email: 'main@example.com' }),
      makeAccount({ id: 'oauth-2', name: 'Backup OAuth', email: 'backup@example.com' }),
      ...Array.from({ length: 18 }, (_, i) => makeSa(i + 1)),
    ];
    const pools: AccountPool[] = [
      makePool({ id: 'pool-1', name: 'Pool A', account_ids: ['sa-1', 'sa-2'] }),
    ];

    const { result } = renderHook(() => useAccountListState(accounts, pools));

    expect(result.current.oauthAccountsCount).toBe(2);
    expect(result.current.saAccountsCount).toBe(18);
    expect(result.current.accTypeFilter).toBe('all');
    expect(result.current.accPoolFilter).toBe('all');
    expect(result.current.accSearch).toBe('');
    expect(result.current.accPageSize).toBe(15);
    expect(result.current.safeAccPage).toBe(1);
    expect(result.current.totalPages).toBe(2);
    expect(result.current.filteredAccounts).toHaveLength(20);
    expect(result.current.pagedAccounts).toHaveLength(15);
    expect(result.current.visiblePageNumbers).toEqual([1, 2]);
    expect(result.current.pagedSaIds).toHaveLength(13);
    expect(result.current.allPagedSasChecked).toBe(false);
  });

  it('filters by type, pool, and search query and resets page to 1 on each change', () => {
    const accounts: GoogleAccount[] = [
      makeAccount({ id: 'oauth-1', name: 'Owner Alpha', email: 'alpha@example.com' }),
      ...Array.from({ length: 20 }, (_, i) => makeSa(i + 1)),
    ];
    const pools: AccountPool[] = [
      makePool({ id: 'pool-1', name: 'Alpha Pool', account_ids: ['sa-1', 'sa-2'] }),
    ];

    const { result } = renderHook(() => useAccountListState(accounts, pools));

    act(() => {
      result.current.setPage(2);
    });
    expect(result.current.safeAccPage).toBe(2);

    act(() => {
      result.current.setTypeFilter('sa');
    });
    expect(result.current.safeAccPage).toBe(1);
    expect(result.current.filteredAccounts.every((a) => a.auth_type === 'service_account')).toBe(
      true
    );

    act(() => {
      result.current.setPage(2);
    });
    expect(result.current.safeAccPage).toBe(2);

    act(() => {
      result.current.setPoolFilter('pool-1');
    });
    expect(result.current.safeAccPage).toBe(1);
    expect(result.current.filteredAccounts.map((a) => a.id)).toEqual(['sa-1', 'sa-2']);

    act(() => {
      result.current.setPoolFilter('__unpooled__');
    });
    expect(result.current.filteredAccounts).toHaveLength(18);

    act(() => {
      result.current.setPage(2);
    });
    expect(result.current.safeAccPage).toBe(2);

    act(() => {
      result.current.setSearch('PROJ-EVEN');
    });
    expect(result.current.safeAccPage).toBe(1);
    expect(result.current.filteredAccounts.every((a) => a.sa_project_id === 'proj-even')).toBe(
      true
    );

    act(() => {
      result.current.resetFilters();
    });
    expect(result.current.accTypeFilter).toBe('all');
    expect(result.current.accPoolFilter).toBe('all');
    expect(result.current.accSearch).toBe('');
    expect(result.current.safeAccPage).toBe(1);
    expect(result.current.filteredAccounts).toHaveLength(21);
  });

  it('clamps safeAccPage when accounts shrink and resets page on pageSize change', () => {
    const initialAccounts = Array.from({ length: 35 }, (_, i) => makeSa(i + 1));
    const { result, rerender } = renderHook(
      ({ accounts }: { accounts: GoogleAccount[] }) => useAccountListState(accounts, []),
      { initialProps: { accounts: initialAccounts } }
    );

    expect(result.current.totalPages).toBe(3);

    act(() => {
      result.current.setPage(3);
    });
    expect(result.current.safeAccPage).toBe(3);
    expect(result.current.pagedAccounts.map((a) => a.id)).toEqual([
      'sa-31',
      'sa-32',
      'sa-33',
      'sa-34',
      'sa-35',
    ]);

    rerender({ accounts: initialAccounts.slice(0, 10) });
    expect(result.current.totalPages).toBe(1);
    expect(result.current.safeAccPage).toBe(1);
    expect(result.current.pagedAccounts).toHaveLength(10);

    rerender({ accounts: [] });
    expect(result.current.totalPages).toBe(1);
    expect(result.current.safeAccPage).toBe(1);
    expect(result.current.pagedAccounts).toEqual([]);

    rerender({ accounts: initialAccounts });
    // Raw accPage was still 3 while accounts shrank, so growing accounts back restores page 3
    expect(result.current.safeAccPage).toBe(3);

    act(() => {
      result.current.setPage(1);
    });
    expect(result.current.safeAccPage).toBe(1);

    act(() => {
      result.current.setPage((prev) => prev + 1);
    });
    expect(result.current.safeAccPage).toBe(2);

    act(() => {
      result.current.setPageSize(30);
    });
    expect(result.current.accPageSize).toBe(30);
    expect(result.current.safeAccPage).toBe(1);
    expect(result.current.totalPages).toBe(2);
    expect(result.current.pagedAccounts).toHaveLength(30);
  });

  it('manages single and paged SA batch selection without clobbering other pages', () => {
    const oauth = makeAccount({ id: 'oauth-1', name: 'OAuth 1' });
    const sas = Array.from({ length: 18 }, (_, i) => makeSa(i + 1));
    const accounts = [oauth, ...sas];

    const { result, rerender } = renderHook(
      ({ accs }: { accs: GoogleAccount[] }) => useAccountListState(accs, []),
      { initialProps: { accs: accounts } }
    );

    // Toggle individual SA and verify deduplication
    act(() => {
      result.current.toggleSaSelection('sa-1', true);
      result.current.toggleSaSelection('sa-1', true);
    });
    expect(result.current.selectedSaIds).toEqual(['sa-1']);
    expect(result.current.allPagedSasChecked).toBe(false);

    // Select all SAs on page 1 (sa-1 .. sa-14, since oauth-1 is index 0)
    act(() => {
      result.current.toggleAllPagedSas(true);
    });
    expect(result.current.pagedSaIds).toHaveLength(14);
    expect(result.current.selectedSaIds).toHaveLength(14);
    expect(result.current.allPagedSasChecked).toBe(true);

    // Navigate to page 2 (sa-15 .. sa-18)
    act(() => {
      result.current.setPage(2);
    });
    expect(result.current.pagedSaIds).toEqual(['sa-15', 'sa-16', 'sa-17', 'sa-18']);
    expect(result.current.allPagedSasChecked).toBe(false);

    // Select all on page 2, then deselect only page 2
    act(() => {
      result.current.toggleAllPagedSas(true);
    });
    expect(result.current.selectedSaIds).toHaveLength(18);
    expect(result.current.allPagedSasChecked).toBe(true);

    act(() => {
      result.current.toggleAllPagedSas(false);
    });
    expect(result.current.selectedSaIds).toHaveLength(14);
    expect(result.current.selectedSaIds).not.toContain('sa-15');
    expect(result.current.selectedSaIds).toContain('sa-1');
    expect(result.current.allPagedSasChecked).toBe(false);

    // Uncheck single SA
    act(() => {
      result.current.toggleSaSelection('sa-1', false);
    });
    expect(result.current.selectedSaIds).not.toContain('sa-1');

    // liveSelectedSas drops removed accounts and ignores non-SA accounts
    rerender({ accs: [oauth, sas[1]] }); // only oauth-1 and sa-2 remain
    expect(result.current.liveSelectedSas.map((a) => a.id)).toEqual(['sa-2']);

    // Clear selection
    act(() => {
      result.current.clearSaSelection();
    });
    expect(result.current.selectedSaIds).toEqual([]);
    expect(result.current.liveSelectedSas).toEqual([]);
  });

  it('clamps non-positive pages/pageSizes and computes somePagedSasChecked for partial selection', () => {
    const accounts = [makeSa(1), makeSa(2)];
    const { result } = renderHook(() => useAccountListState(accounts, []));

    act(() => {
      result.current.setPage(0);
    });
    expect(result.current.safeAccPage).toBe(1);

    act(() => {
      result.current.setPage(-10);
    });
    expect(result.current.safeAccPage).toBe(1);

    act(() => {
      result.current.setPageSize(0);
    });
    expect(result.current.accPageSize).toBe(1);
    expect(result.current.totalPages).toBe(2);

    act(() => {
      result.current.setPageSize(Number.NaN);
    });
    expect(result.current.accPageSize).toBe(15);

    expect(result.current.somePagedSasChecked).toBe(false);
    act(() => {
      result.current.toggleSaSelection('sa-1', true);
    });
    expect(result.current.allPagedSasChecked).toBe(false);
    expect(result.current.somePagedSasChecked).toBe(true);

    act(() => {
      result.current.toggleSaSelection('sa-2', true);
    });
    expect(result.current.allPagedSasChecked).toBe(true);
    expect(result.current.somePagedSasChecked).toBe(false);
  });

  it('normalizes non-finite page values and resets stale poolFilter to all when pool is deleted', () => {
    const accounts = [makeSa(1), makeSa(2)];
    const poolA = makePool({ id: 'pool-a', name: 'Pool A', account_ids: ['sa-1'] });
    const { result, rerender } = renderHook(
      ({ pools }: { pools: AccountPool[] }) => useAccountListState(accounts, pools),
      { initialProps: { pools: [poolA] } }
    );

    act(() => {
      result.current.setPage(Number.NaN);
    });
    expect(result.current.safeAccPage).toBe(1);
    expect(result.current.pagedAccounts).toHaveLength(2);

    act(() => {
      result.current.setPage(Number.POSITIVE_INFINITY);
    });
    expect(result.current.safeAccPage).toBe(1);

    act(() => {
      result.current.setPoolFilter('pool-a');
    });
    expect(result.current.accPoolFilter).toBe('pool-a');
    expect(result.current.filteredAccounts).toHaveLength(1);

    rerender({ pools: [] });
    expect(result.current.accPoolFilter).toBe('all');
    expect(result.current.filteredAccounts).toHaveLength(2);
  });
});
