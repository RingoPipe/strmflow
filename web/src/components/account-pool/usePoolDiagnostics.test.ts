import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../api/accounts';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';
import { makePool } from '../../test/fixtures';
import { usePoolDiagnostics } from './usePoolDiagnostics';

afterEach(() => {
  vi.restoreAllMocks();
});

describe('usePoolDiagnostics', () => {
  it('runs handleTestPool, expands pool on success, and reports partial failures or API errors', async () => {
    const expandPool = vi.fn();
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    vi.spyOn(accountsApi, 'testPoolAccounts')
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        total: 2,
        ok_count: 2,
        results: [],
      })
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        total: 2,
        ok_count: 1,
        results: [],
      })
      .mockRejectedValueOnce(new Error('测活超时'));

    const { result } = renderHook(() => usePoolDiagnostics({ expandPool }));

    await act(async () => {
      await result.current.handleTestPool('pool-1');
    });
    expect(expandPool).toHaveBeenCalledWith('pool-1');
    expect(result.current.testReports['pool-1']?.ok_count).toBe(2);
    expect(result.current.testingPoolId).toBe('');
    expect(refreshSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      await result.current.handleTestPool('pool-1');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '测活完成：正常 1，异常 1' })
    );

    await act(async () => {
      await result.current.handleTestPool('pool-1');
    });
    expect(result.current.testingPoolId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '测活超时' })
    );
  });

  it('handles resetPoolHealth and probePoolRoles including drive target and refresh errors', async () => {
    const pool = makePool({ id: 'pool-1', name: '诊断号池' });
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValueOnce(undefined)
      .mockRejectedValueOnce(new Error('刷新失败'));

    vi.spyOn(accountsApi, 'resetPoolHealth')
      .mockResolvedValueOnce({ ok: true, reset_count: 2 })
      .mockRejectedValueOnce(new Error('重置失败'));

    const probeSpy = vi.spyOn(accountsApi, 'probePoolRoles').mockResolvedValueOnce({
      pool_id: 'pool-1',
      drives_probed: 1,
      roles: [],
      summary_by_drive: [
        {
          drive_id: 'drv-1',
          drive_name: 'Movies',
          manager: 1,
          content_manager: 0,
          contributor: 0,
          commenter: 0,
          viewer: 2,
          no_access: 0,
          error: 0,
        },
      ],
    });

    const { result } = renderHook(() => usePoolDiagnostics({ expandPool: vi.fn() }));

    act(() => {
      result.current.setSelectedRoleDriveByPool({ 'pool-1': 'drv-1' });
    });
    expect(result.current.selectedRoleDriveByPool).toEqual({ 'pool-1': 'drv-1' });

    await act(async () => {
      await result.current.handleResetPoolHealth(pool);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '已重置「诊断号池」内全部账号的冷却与异常状态',
      })
    );

    await act(async () => {
      await result.current.handleResetPoolHealth(pool);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '重置失败' })
    );

    await act(async () => {
      await result.current.handleProbePoolRoles(pool, 'drv-1');
    });
    expect(probeSpy).toHaveBeenCalledWith('pool-1', 'drv-1', { signal: expect.any(AbortSignal) });
    expect(result.current.probingRolesPoolId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '刷新失败' })
    );
  });

  it('prevents duplicate same-pool diagnostics and suppresses post-unmount reset toasts', async () => {
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain').mockResolvedValue(undefined);
    let resolveTest!: (v: Awaited<ReturnType<typeof accountsApi.testPoolAccounts>>) => void;
    let resolveProbe!: (v: Awaited<ReturnType<typeof accountsApi.probePoolRoles>>) => void;
    let resolveReset!: (v: { ok: boolean; reset_count: number }) => void;

    const testSpy = vi.spyOn(accountsApi, 'testPoolAccounts').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveTest = resolve;
        })
    );
    const probeSpy = vi.spyOn(accountsApi, 'probePoolRoles').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveProbe = resolve;
        })
    );
    const resetSpy = vi.spyOn(accountsApi, 'resetPoolHealth').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveReset = resolve;
        })
    );

    const pool = makePool({ id: 'pool-dup', name: '防重入池' });
    const { result, unmount } = renderHook(() => usePoolDiagnostics({ expandPool: vi.fn() }));

    let testPromise!: Promise<void>;
    let probePromise!: Promise<void>;
    let resetPromise!: Promise<void>;
    act(() => {
      testPromise = result.current.handleTestPool('pool-dup');
      void result.current.handleTestPool('pool-dup');
      probePromise = result.current.handleProbePoolRoles(pool, 'drv-1');
      void result.current.handleProbePoolRoles(pool, 'drv-1');
      resetPromise = result.current.handleResetPoolHealth(pool);
      void result.current.handleResetPoolHealth(pool);
    });

    expect(testSpy).toHaveBeenCalledTimes(1);
    expect(probeSpy).toHaveBeenCalledTimes(1);
    expect(resetSpy).toHaveBeenCalledTimes(1);
    expect(result.current.resettingPoolId).toBe('pool-dup');

    unmount();

    await act(async () => {
      resolveTest({ pool_id: 'pool-dup', total: 1, ok_count: 1, results: [] });
      resolveProbe({ pool_id: 'pool-dup', drives_probed: 1, roles: [], summary_by_drive: [] });
      resolveReset({ ok: true, reset_count: 1 });
      await Promise.all([testPromise, probePromise, resetPromise]);
    });

    expect(getToasts()).toHaveLength(0);
  });
});
