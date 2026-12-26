import type { ReactNode } from 'react';
import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import type { AccountAuditResp, CleanupInvalidAccountsResp } from '../../../types/accounts';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import type { AccountAuditItem } from './auditHelpers';
import { useInvalidAccountAudit } from './useInvalidAccountAudit';
import { getToasts } from '../../../stores/toastStore';

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeAuditItem(overrides: Partial<AccountAuditItem> = {}): AccountAuditItem {
  return {
    account_id: 'acc-1',
    name: 'Account 1',
    email: 'acc1@example.com',
    auth_type: 'oauth',
    sa_project_id: '',
    enabled: true,
    status: 'ok',
    latency_ms: 35,
    reason: 'OK',
    pool_names: [],
    bound_drives: [],
    is_drive_primary: false,
    ...overrides,
  };
}

function makeAuditResp(overrides: Partial<AccountAuditResp> = {}): AccountAuditResp {
  return {
    pool_id: '',
    pool_name: '',
    total: 0,
    ok_count: 0,
    dead_count: 0,
    no_drive_count: 0,
    transient_count: 0,
    dangling_account_ids: [],
    items: [],
    ...overrides,
  };
}

const wrapper = ({ children }: { children: ReactNode }) => (
  <ConfirmProvider>{children}</ConfirmProvider>
);

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useInvalidAccountAudit', () => {
  it('audits on mount, sets filterMode to all when healthy, and re-audits when poolId changes', async () => {
    const auditSpy = vi
      .spyOn(accountsApi, 'auditAccounts')
      .mockResolvedValueOnce(
        makeAuditResp({
          total: 1,
          ok_count: 1,
          items: [makeAuditItem({ account_id: 'ok-1', status: 'ok' })],
        })
      )
      .mockResolvedValueOnce(
        makeAuditResp({
          pool_id: 'pool-2',
          pool_name: 'Pool 2',
          total: 2,
          ok_count: 1,
          dead_count: 1,
          items: [
            makeAuditItem({ account_id: 'ok-1', status: 'ok' }),
            makeAuditItem({ account_id: 'dead-1', status: 'dead' }),
          ],
        })
      );

    const onCleaned = vi.fn().mockResolvedValue(undefined);

    const { result, rerender } = renderHook(
      ({ poolId, poolName }: { poolId: string; poolName: string }) =>
        useInvalidAccountAudit({ poolId, poolName, onCleaned }),
      {
        initialProps: { poolId: '', poolName: '' },
        wrapper,
      }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(auditSpy).toHaveBeenCalledWith('', { signal: expect.any(AbortSignal) });
    expect(result.current.filterMode).toBe('all');
    expect(result.current.cleanupMode).toBe('delete_accounts');
    expect(result.current.selectedIds).toEqual([]);
    expect(result.current.canExecute).toBe(false);

    rerender({ poolId: 'pool-2', poolName: 'Pool 2' });

    await waitFor(() => {
      expect(auditSpy).toHaveBeenCalledWith('pool-2', { signal: expect.any(AbortSignal) });
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.filterMode).toBe('abnormal');
    expect(result.current.selectedIds).toEqual(['dead-1']);
    expect(result.current.canExecute).toBe(true);
  });

  it('toggles account selection without duplicates and supports clearSelection and selectAllDead', async () => {
    vi.spyOn(accountsApi, 'auditAccounts').mockResolvedValueOnce(
      makeAuditResp({
        total: 3,
        dead_count: 2,
        ok_count: 1,
        items: [
          makeAuditItem({ account_id: 'dead-1', status: 'dead', is_drive_primary: false }),
          makeAuditItem({ account_id: 'dead-primary', status: 'dead', is_drive_primary: true }),
          makeAuditItem({ account_id: 'ok-1', status: 'ok' }),
        ],
      })
    );

    const { result } = renderHook(
      () =>
        useInvalidAccountAudit({
          poolId: 'pool-1',
          poolName: 'Main Pool',
          onCleaned: vi.fn().mockResolvedValue(undefined),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.cleanupMode).toBe('remove_from_pool');
    expect(result.current.selectedIds).toEqual(['dead-1']);

    act(() => {
      result.current.toggleAccountSelection('dead-1', true);
    });
    expect(result.current.selectedIds).toEqual(['dead-1']);

    act(() => {
      result.current.toggleAccountSelection('ok-1', true);
    });
    expect(result.current.selectedIds).toEqual(['dead-1', 'ok-1']);

    act(() => {
      result.current.toggleAccountSelection('dead-1', false);
    });
    expect(result.current.selectedIds).toEqual(['ok-1']);

    act(() => {
      result.current.clearSelection();
    });
    expect(result.current.selectedIds).toEqual([]);

    act(() => {
      result.current.selectAllDead();
    });
    expect(result.current.selectedIds).toEqual(['dead-1']);
  });

  it('surfaces cleanup API errors via notify and resets cleaning state', async () => {
    vi.spyOn(accountsApi, 'auditAccounts').mockResolvedValueOnce(
      makeAuditResp({
        total: 0,
        dangling_account_ids: ['dangling-1'],
      })
    );
    vi.spyOn(accountsApi, 'cleanupInvalidAccounts').mockRejectedValueOnce(
      new Error('cleanup failed')
    );

    const onCleaned = vi.fn().mockResolvedValue(undefined);
    const { result } = renderHook(
      () =>
        useInvalidAccountAudit({
          poolId: '',
          poolName: '',
          onCleaned,
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    expect(result.current.hasDangling).toBe(true);
    expect(result.current.canExecute).toBe(true);

    await act(async () => {
      await result.current.handleExecuteCleanup();
    });

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'cleanup failed' })
    );
    expect(result.current.cleaning).toBe(false);
    expect(onCleaned).not.toHaveBeenCalled();
  });

  it('aborts stale pool audit on poolId switch, resets selectedIds, and ignores late responses', async () => {
    const first = createDeferred<AccountAuditResp>();
    const second = createDeferred<AccountAuditResp>();
    const signals: (AbortSignal | undefined)[] = [];

    vi.spyOn(accountsApi, 'auditAccounts').mockImplementation((_poolId, opts) => {
      signals.push(opts?.signal);
      return signals.length === 1 ? first.promise : second.promise;
    });

    const { result, rerender } = renderHook(
      ({ poolId, poolName }: { poolId: string; poolName: string }) =>
        useInvalidAccountAudit({
          poolId,
          poolName,
          onCleaned: vi.fn().mockResolvedValue(undefined),
        }),
      { initialProps: { poolId: 'pool-a', poolName: 'Pool A' }, wrapper }
    );

    await waitFor(() => {
      expect(signals).toHaveLength(1);
    });
    expect(result.current.loading).toBe(true);
    expect(signals[0]?.aborted).toBe(false);

    rerender({ poolId: 'pool-b', poolName: 'Pool B' });
    await waitFor(() => {
      expect(signals).toHaveLength(2);
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);
    expect(result.current.audit).toBeNull();
    expect(result.current.selectedIds).toEqual([]);

    await act(async () => {
      second.resolve(
        makeAuditResp({
          pool_id: 'pool-b',
          pool_name: 'Pool B',
          total: 1,
          dead_count: 1,
          items: [makeAuditItem({ account_id: 'dead-b', status: 'dead' })],
        })
      );
      await Promise.resolve();
    });

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });
    expect(result.current.audit?.pool_id).toBe('pool-b');
    expect(result.current.selectedIds).toEqual(['dead-b']);

    await act(async () => {
      first.resolve(
        makeAuditResp({
          pool_id: 'pool-a',
          pool_name: 'Pool A',
          total: 1,
          dead_count: 1,
          items: [makeAuditItem({ account_id: 'dead-a', status: 'dead' })],
        })
      );
      await Promise.resolve();
    });

    expect(result.current.audit?.pool_id).toBe('pool-b');
    expect(result.current.selectedIds).toEqual(['dead-b']);
    expect(getToasts()).toHaveLength(0);
  });

  it('aborts pending audit on unmount and suppresses post-unmount error toasts', async () => {
    const pending = createDeferred<AccountAuditResp>();
    let capturedSignal: AbortSignal | undefined;
    vi.spyOn(accountsApi, 'auditAccounts').mockImplementation((_poolId, opts) => {
      capturedSignal = opts?.signal;
      return pending.promise;
    });

    const { unmount } = renderHook(
      () =>
        useInvalidAccountAudit({
          poolId: 'pool-a',
          poolName: 'Pool A',
          onCleaned: vi.fn().mockResolvedValue(undefined),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(capturedSignal).toBeDefined();
    });
    expect(capturedSignal?.aborted).toBe(false);

    unmount();
    expect(capturedSignal?.aborted).toBe(true);

    await act(async () => {
      pending.reject(new Error('late audit error'));
      await Promise.resolve();
    });
    expect(getToasts()).toHaveLength(0);
  });

  it('guards handleExecuteCleanup against poolId switches while cleanup is in flight', async () => {
    const cleanupDeferred = createDeferred<CleanupInvalidAccountsResp>();
    const auditPoolB = createDeferred<AccountAuditResp>();

    const auditSpy = vi
      .spyOn(accountsApi, 'auditAccounts')
      .mockResolvedValueOnce(
        makeAuditResp({
          pool_id: 'pool-a',
          pool_name: 'Pool A',
          total: 0,
          dangling_account_ids: ['dangling-a'],
        })
      )
      .mockImplementationOnce(() => auditPoolB.promise);
    vi.spyOn(accountsApi, 'cleanupInvalidAccounts').mockReturnValueOnce(cleanupDeferred.promise);

    const onCleaned = vi.fn().mockResolvedValue(undefined);
    const { result, rerender } = renderHook(
      ({ poolId, poolName }: { poolId: string; poolName: string }) =>
        useInvalidAccountAudit({ poolId, poolName, onCleaned }),
      { initialProps: { poolId: 'pool-a', poolName: 'Pool A' }, wrapper }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    let cleanupPromise!: Promise<void>;
    act(() => {
      cleanupPromise = result.current.handleExecuteCleanup();
    });
    expect(result.current.cleaning).toBe(true);

    rerender({ poolId: 'pool-b', poolName: 'Pool B' });
    expect(result.current.cleaning).toBe(false);
    expect(result.current.cleanRes).toBeNull();

    await act(async () => {
      cleanupDeferred.resolve({
        ok: true,
        mode: 'remove_from_pool',
        deleted_count: 0,
        removed_from_pool: 0,
        dangling_pruned: 1,
        skipped_bound: [],
      });
      await cleanupPromise;
    });

    expect(result.current.cleanRes).toBeNull();
    expect(getToasts()).toHaveLength(0);
    expect(onCleaned).not.toHaveBeenCalled();
    expect(auditSpy).toHaveBeenCalledTimes(2);
  });

  it('skips follow-up audit when unmounted during onCleaned and suppresses stale cleanup error toasts', async () => {
    const onCleanedDeferred = createDeferred<void>();
    const auditSpy = vi.spyOn(accountsApi, 'auditAccounts').mockResolvedValueOnce(
      makeAuditResp({
        pool_id: 'pool-a',
        pool_name: 'Pool A',
        total: 0,
        dangling_account_ids: ['dangling-a'],
      })
    );
    vi.spyOn(accountsApi, 'cleanupInvalidAccounts').mockResolvedValueOnce({
      ok: true,
      mode: 'remove_from_pool',
      deleted_count: 0,
      removed_from_pool: 0,
      dangling_pruned: 1,
      skipped_bound: [],
    });

    const { result, unmount } = renderHook(
      () =>
        useInvalidAccountAudit({
          poolId: 'pool-a',
          poolName: 'Pool A',
          onCleaned: () => onCleanedDeferred.promise,
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    let cleanupPromise!: Promise<void>;
    act(() => {
      cleanupPromise = result.current.handleExecuteCleanup();
    });

    await waitFor(() => {
      expect(result.current.cleanRes?.dangling_pruned).toBe(1);
    });

    unmount();
    onCleanedDeferred.resolve(undefined);
    await act(async () => {
      await cleanupPromise;
    });
    expect(auditSpy).toHaveBeenCalledTimes(1);

    const errDeferred = createDeferred<CleanupInvalidAccountsResp>();
    vi.spyOn(accountsApi, 'auditAccounts').mockResolvedValueOnce(
      makeAuditResp({
        pool_id: 'pool-b',
        pool_name: 'Pool B',
        total: 0,
        dangling_account_ids: ['dangling-b'],
      })
    );
    vi.spyOn(accountsApi, 'cleanupInvalidAccounts').mockReturnValueOnce(errDeferred.promise);

    const hook2 = renderHook(
      () =>
        useInvalidAccountAudit({
          poolId: 'pool-b',
          poolName: 'Pool B',
          onCleaned: vi.fn().mockResolvedValue(undefined),
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(hook2.result.current.loading).toBe(false);
    });

    let errCleanupPromise!: Promise<void>;
    act(() => {
      errCleanupPromise = hook2.result.current.handleExecuteCleanup();
    });
    hook2.unmount();

    const toastsBefore = getToasts().length;
    errDeferred.reject(new Error('late cleanup failure'));
    await act(async () => {
      await errCleanupPromise;
    });
    expect(getToasts()).toHaveLength(toastsBefore);
  });

  it('does not let a stale pool-A cleanup settlement clear pool-B pending lock', async () => {
    const cleanupA = createDeferred<CleanupInvalidAccountsResp>();
    const cleanupB = createDeferred<CleanupInvalidAccountsResp>();

    vi.spyOn(accountsApi, 'auditAccounts')
      .mockResolvedValueOnce(
        makeAuditResp({
          pool_id: 'pool-a',
          pool_name: 'Pool A',
          total: 0,
          dangling_account_ids: ['dangling-a'],
        })
      )
      .mockResolvedValueOnce(
        makeAuditResp({
          pool_id: 'pool-b',
          pool_name: 'Pool B',
          total: 0,
          dangling_account_ids: ['dangling-b'],
        })
      )
      .mockResolvedValueOnce(
        makeAuditResp({
          pool_id: 'pool-b',
          pool_name: 'Pool B',
          total: 0,
        })
      );

    const cleanupSpy = vi
      .spyOn(accountsApi, 'cleanupInvalidAccounts')
      .mockReturnValueOnce(cleanupA.promise)
      .mockReturnValueOnce(cleanupB.promise);

    const { result, rerender } = renderHook(
      ({ poolId, poolName }: { poolId: string; poolName: string }) =>
        useInvalidAccountAudit({
          poolId,
          poolName,
          onCleaned: vi.fn().mockResolvedValue(undefined),
        }),
      { initialProps: { poolId: 'pool-a', poolName: 'Pool A' }, wrapper }
    );

    await waitFor(() => {
      expect(result.current.loading).toBe(false);
    });

    // Start pool-A cleanup
    let cleanupAPromise!: Promise<void>;
    act(() => {
      cleanupAPromise = result.current.handleExecuteCleanup();
    });
    expect(cleanupSpy).toHaveBeenCalledTimes(1);

    // Switch to pool-B and wait for its audit to complete
    rerender({ poolId: 'pool-b', poolName: 'Pool B' });
    await waitFor(() => {
      expect(result.current.loading).toBe(false);
      expect(result.current.audit?.pool_id).toBe('pool-b');
    });

    // Start pool-B cleanup
    let cleanupBPromise!: Promise<void>;
    act(() => {
      cleanupBPromise = result.current.handleExecuteCleanup();
    });
    expect(cleanupSpy).toHaveBeenCalledTimes(2);

    // Settle stale pool-A cleanup while pool-B cleanup is still in flight
    await act(async () => {
      cleanupA.resolve({
        ok: true,
        mode: 'remove_from_pool',
        deleted_count: 0,
        removed_from_pool: 0,
        dangling_pruned: 1,
        skipped_bound: [],
      });
      await cleanupAPromise;
    });

    // Pool-B lock must still be active; re-invoking handleExecuteCleanup must be ignored
    await act(async () => {
      await result.current.handleExecuteCleanup();
    });
    expect(cleanupSpy).toHaveBeenCalledTimes(2);
    expect(result.current.cleaning).toBe(true);

    // Finish pool-B cleanup cleanly
    await act(async () => {
      cleanupB.resolve({
        ok: true,
        mode: 'remove_from_pool',
        deleted_count: 0,
        removed_from_pool: 0,
        dangling_pruned: 1,
        skipped_bound: [],
      });
      await cleanupBPromise;
    });
    expect(result.current.cleaning).toBe(false);
  });
});
