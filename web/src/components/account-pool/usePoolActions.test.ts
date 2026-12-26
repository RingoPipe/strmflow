import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../api/accounts';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { makePool } from '../../test/fixtures';
import { usePoolActions } from './usePoolActions';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('usePoolActions', () => {
  it('composes diagnostics, modal actions, and deletion state with expandPool forwarding', async () => {
    const expandPool = vi.fn();
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain').mockResolvedValue(undefined);
    vi.spyOn(accountsApi, 'testPoolAccounts').mockResolvedValueOnce({
      pool_id: 'pool-1',
      total: 1,
      ok_count: 1,
      results: [],
    });

    const pool = makePool({ id: 'pool-1', name: '组合测试池' });
    const { result } = renderHook(() => usePoolActions({ expandPool }));

    await act(async () => {
      await result.current.handleTestPool('pool-1');
    });
    expect(expandPool).toHaveBeenCalledWith('pool-1');
    expect(result.current.testReports['pool-1']?.total).toBe(1);

    act(() => {
      result.current.handleOpenAuthModal(pool, 'cleanup');
      result.current.setDeletingPool(pool);
      result.current.setDeletePoolIncludeLocalSas(true);
    });
    expect(result.current.authModalState).toEqual({ pool, initialTab: 'cleanup' });
    expect(result.current.deletingPool).toEqual(pool);
    expect(result.current.deletePoolIncludeLocalSas).toBe(true);
  });
});
