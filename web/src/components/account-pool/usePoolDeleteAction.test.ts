import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../api/accounts';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';
import { makePool } from '../../test/fixtures';
import { usePoolDeleteAction } from './usePoolDeleteAction';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('usePoolDeleteAction', () => {
  it('ignores confirmation when no pool is selected', async () => {
    const deleteSpy = vi.spyOn(accountsApi, 'deletePool');
    const { result } = renderHook(() => usePoolDeleteAction());

    await act(async () => {
      await result.current.handleConfirmDeletePool();
    });

    expect(deleteSpy).not.toHaveBeenCalled();
    expect(result.current.deletingPoolBusy).toBe(false);
  });

  it('deletes pool with and without local SAs and refreshes accounts domain', async () => {
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const deleteSpy = vi
      .spyOn(accountsApi, 'deletePool')
      .mockResolvedValueOnce({ ok: true, deleted_sa_count: 0 })
      .mockResolvedValueOnce({ ok: true, deleted_sa_count: 2 });

    const pool = makePool({ id: 'pool-1', name: '待删号池' });
    const { result } = renderHook(() => usePoolDeleteAction());

    act(() => {
      result.current.setDeletingPool(pool);
      result.current.setDeletePoolIncludeLocalSas(false);
    });
    await act(async () => {
      await result.current.handleConfirmDeletePool();
    });

    expect(deleteSpy).toHaveBeenNthCalledWith(1, 'pool-1', false);
    expect(result.current.deletingPool).toBeNull();
    expect(result.current.deletingPoolBusy).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '已删除号池「待删号池」（池内账号记录已保留）',
      })
    );

    act(() => {
      result.current.setDeletingPool(pool);
      result.current.setDeletePoolIncludeLocalSas(true);
    });
    await act(async () => {
      await result.current.handleConfirmDeletePool();
    });

    expect(deleteSpy).toHaveBeenNthCalledWith(2, 'pool-1', true);
    expect(refreshSpy).toHaveBeenCalledTimes(2);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '已删除号池「待删号池」，已同步删除 2 个本地 SA 记录',
      })
    );
  });

  it('notifies error and clears busy flag when deletePool fails', async () => {
    vi.spyOn(accountsApi, 'deletePool').mockRejectedValueOnce(new Error('权限不足'));
    const pool = makePool({ id: 'pool-1', name: '受保护号池' });
    const { result } = renderHook(() => usePoolDeleteAction());

    act(() => {
      result.current.setDeletingPool(pool);
    });
    await act(async () => {
      await result.current.handleConfirmDeletePool();
    });

    expect(result.current.deletingPool).toEqual(pool);
    expect(result.current.deletingPoolBusy).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '权限不足' })
    );
  });

  it('ignores concurrent delete confirmations and skips state updates after unmount', async () => {
    let resolveDelete!: (value: { ok: boolean; deleted_sa_count: number }) => void;
    const deleteSpy = vi.spyOn(accountsApi, 'deletePool').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveDelete = resolve;
        })
    );
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const pool = makePool({ id: 'pool-race', name: '并发号池' });
    const { result, unmount } = renderHook(() => usePoolDeleteAction());

    act(() => {
      result.current.setDeletingPool(pool);
    });

    let firstPromise!: Promise<void>;
    act(() => {
      firstPromise = result.current.handleConfirmDeletePool();
      void result.current.handleConfirmDeletePool();
    });

    expect(deleteSpy).toHaveBeenCalledTimes(1);
    expect(result.current.deletingPoolBusy).toBe(true);

    // Dismissing modal or toggling options while deletion is in flight is ignored
    act(() => {
      result.current.setDeletingPool(null);
      result.current.setDeletePoolIncludeLocalSas(true);
    });
    expect(result.current.deletingPool).toEqual(pool);
    expect(result.current.deletePoolIncludeLocalSas).toBe(false);

    unmount();
    resolveDelete({ ok: true, deleted_sa_count: 1 });
    await act(async () => {
      await firstPromise;
    });

    expect(refreshSpy).toHaveBeenCalledTimes(1);
  });
});
