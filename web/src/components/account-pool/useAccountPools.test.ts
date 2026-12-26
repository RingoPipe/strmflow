import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../api/accounts';
import { makeAccount, makeDrive, makePool } from '../../test/fixtures';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  PoolSaEmailsResp,
} from '../../types/accounts';
import { useAccountPools, type UseAccountPoolsParams } from './useAccountPools';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeHealth(overrides: Partial<AccountHealthSnapshot> = {}): AccountHealthSnapshot {
  return {
    account_id: 'acc-1',
    status: 'healthy',
    inflight: 1,
    total_requests: 10,
    total_errors: 0,
    avg_latency_ms: 40,
    consecutive_failures: 0,
    cooldown_remaining_secs: 0,
    dead_reason: null,
    denied_drives: [],
    ...overrides,
  };
}

function makeRole(overrides: Partial<AccountDriveRole> = {}): AccountDriveRole {
  return {
    account_id: 'acc-1',
    drive_id: 'drv-1',
    role: 'content_manager',
    can_read: true,
    can_upload: true,
    can_trash_move: true,
    error: '',
    checked_at: '2026-01-01T00:00:00Z',
    ...overrides,
  };
}

const enabledAcc = makeAccount({ id: 'acc-1', name: 'OAuth 1', enabled: true });
const disabledAcc = makeAccount({ id: 'acc-2', name: 'Disabled SA', enabled: false });
const pool1 = makePool({ id: 'pool-1', name: '主力并发池', account_ids: ['acc-1'] });
const pool2 = makePool({ id: 'pool-2', name: '备用号池', account_ids: [] });
const drive1 = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies TD', pool_id: 'pool-1' });

function makeParams(overrides: Partial<UseAccountPoolsParams> = {}): UseAccountPoolsParams {
  return {
    accounts: [enabledAcc, disabledAcc],
    pools: [pool1, pool2],
    healthList: [makeHealth({ account_id: 'acc-1' })],
    driveRoles: [makeRole({ account_id: 'acc-1', drive_id: 'drv-1' })],
    drives: [drive1],
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useAccountPools', () => {
  it('builds healthMap, roleMap, and accountMap lookup maps', () => {
    const { result } = renderHook(() => useAccountPools(makeParams()));

    expect(result.current.accountMap.get('acc-1')?.name).toBe('OAuth 1');
    expect(result.current.healthMap.get('acc-1')?.status).toBe('healthy');
    expect(result.current.roleMap.get('acc-1::drv-1')?.role).toBe('content_manager');
  });

  it('persists collapsed pool state to localStorage and tolerates invalid JSON or storage errors', () => {
    // Corrupted JSON in localStorage falls back cleanly to {}
    localStorage.setItem('strmflow_collapsed_pools', '{bad-json');
    const { result } = renderHook(() => useAccountPools(makeParams()));
    expect(result.current.collapsedPools).toEqual({});
    expect(result.current.allCollapsed).toBe(false);

    // Toggle individual pool
    act(() => {
      result.current.togglePoolCollapsed('pool-1');
    });
    expect(result.current.collapsedPools['pool-1']).toBe(true);
    expect(result.current.allCollapsed).toBe(false);
    expect(JSON.parse(localStorage.getItem('strmflow_collapsed_pools') || '{}')).toEqual({
      'pool-1': true,
    });

    // Toggle all collapsed -> collapses both
    act(() => {
      result.current.toggleAllPoolsCollapsed();
    });
    expect(result.current.allCollapsed).toBe(true);
    expect(result.current.collapsedPools).toEqual({ 'pool-1': true, 'pool-2': true });

    // Toggle all again -> expands both
    act(() => {
      result.current.toggleAllPoolsCollapsed();
    });
    expect(result.current.allCollapsed).toBe(false);
    expect(result.current.collapsedPools).toEqual({ 'pool-1': false, 'pool-2': false });

    // Storage quota error does not throw
    vi.spyOn(localStorage, 'setItem').mockImplementationOnce(() => {
      throw new Error('QuotaExceededError');
    });
    expect(() => {
      act(() => {
        result.current.togglePoolCollapsed('pool-2');
      });
    }).not.toThrow();
    expect(result.current.collapsedPools['pool-2']).toBe(true);
  });

  it('opens new pool draft with enabled accounts only, toggles members, validates and saves pool', async () => {
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const saveSpy = vi.spyOn(accountsApi, 'savePool').mockResolvedValueOnce(pool1);

    const { result } = renderHook(() => useAccountPools(makeParams()));

    // toggleMember is a no-op when editingPool is null
    act(() => {
      result.current.toggleMember('acc-1');
    });
    expect(result.current.editingPool).toBeNull();

    // openNewPool includes only enabled accounts
    act(() => {
      result.current.openNewPool();
    });
    expect(result.current.editingPool).toEqual({
      name: '',
      description: '',
      account_ids: ['acc-1'],
      strategy: 'least_inflight',
      cooldown_base_secs: 15,
    });

    // Empty name validation
    await act(async () => {
      await result.current.handleSavePool();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请填写号池名称' })
    );
    expect(saveSpy).not.toHaveBeenCalled();

    // Toggle member add & remove
    act(() => {
      result.current.toggleMember('acc-2');
    });
    expect(result.current.editingPool?.account_ids).toEqual(['acc-1', 'acc-2']);
    act(() => {
      result.current.toggleMember('acc-1');
    });
    expect(result.current.editingPool?.account_ids).toEqual(['acc-2']);

    // Save with trimmed name & description
    act(() => {
      result.current.setEditingPool({
        ...result.current.editingPool!,
        name: '  新并发池  ',
        description: '  备注信息  ',
      });
    });

    await act(async () => {
      await result.current.handleSavePool();
    });

    expect(saveSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        name: '新并发池',
        description: '备注信息',
        account_ids: ['acc-2'],
      })
    );
    expect(result.current.saving).toBe(false);
    expect(result.current.editingPool).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '号池「新并发池」已保存' })
    );
    expect(refreshSpy).toHaveBeenCalledTimes(1);
  });

  it('handles savePool API error and resets saving flag', async () => {
    vi.spyOn(accountsApi, 'savePool').mockRejectedValueOnce(new Error('重名冲突'));

    const { result } = renderHook(() => useAccountPools(makeParams()));
    act(() => {
      result.current.setEditingPool({
        name: '冲突池',
        description: '',
        account_ids: ['acc-1'],
        strategy: 'round_robin',
        cooldown_base_secs: 15,
      });
    });

    await act(async () => {
      await result.current.handleSavePool();
    });

    expect(result.current.saving).toBe(false);
    expect(result.current.editingPool).not.toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '重名冲突' })
    );
  });

  it('deletes pool with and without local SA deletion and handles delete errors', async () => {
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const deleteSpy = vi
      .spyOn(accountsApi, 'deletePool')
      .mockResolvedValueOnce({ ok: true, deleted_sa_count: 0 })
      .mockResolvedValueOnce({ ok: true, deleted_sa_count: 3 })
      .mockRejectedValueOnce(new Error('删除被拒绝'));

    const { result } = renderHook(() => useAccountPools(makeParams()));

    // No-op when deletingPool is null
    await act(async () => {
      await result.current.handleConfirmDeletePool();
    });
    expect(deleteSpy).not.toHaveBeenCalled();

    // Delete without local SA deletion
    act(() => {
      result.current.setDeletingPool(pool1);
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
        text: '已删除号池「主力并发池」（池内账号记录已保留）',
      })
    );

    // Delete with local SA deletion
    act(() => {
      result.current.setDeletingPool(pool2);
      result.current.setDeletePoolIncludeLocalSas(true);
    });
    await act(async () => {
      await result.current.handleConfirmDeletePool();
    });
    expect(deleteSpy).toHaveBeenNthCalledWith(2, 'pool-2', true);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '已删除号池「备用号池」，已同步删除 3 个本地 SA 记录',
      })
    );
    expect(refreshSpy).toHaveBeenCalledTimes(2);

    // Delete error
    act(() => {
      result.current.setDeletingPool(pool1);
    });
    await act(async () => {
      await result.current.handleConfirmDeletePool();
    });
    expect(result.current.deletingPoolBusy).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '删除被拒绝' })
    );
  });

  it('runs handleTestPool, auto-expands collapsed pool, and reports full success, partial failure, and API errors', async () => {
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain').mockResolvedValue(undefined);
    const testSpy = vi
      .spyOn(accountsApi, 'testPoolAccounts')
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        total: 2,
        ok_count: 2,
        results: [
          {
            account_id: 'acc-1',
            name: 'OAuth 1',
            email: 'a@example.com',
            ok: true,
            latency_ms: 50,
            message: 'ok',
          },
        ],
      })
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        total: 2,
        ok_count: 1,
        results: [],
      })
      .mockRejectedValueOnce(new Error('Token service 502'));

    const { result } = renderHook(() => useAccountPools(makeParams()));

    // Collapse pool-1 first to verify handleTestPool expands it
    act(() => {
      result.current.togglePoolCollapsed('pool-1');
    });
    expect(result.current.collapsedPools['pool-1']).toBe(true);

    // Full success
    await act(async () => {
      await result.current.handleTestPool('pool-1');
    });
    expect(testSpy).toHaveBeenCalledWith('pool-1', { signal: expect.any(AbortSignal) });
    expect(result.current.testingPoolId).toBe('');
    expect(result.current.collapsedPools['pool-1']).toBe(false);
    expect(result.current.testReports['pool-1']?.ok_count).toBe(2);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '测活完成：2 / 2 个账号令牌签发正常' })
    );

    // Partial failure
    await act(async () => {
      await result.current.handleTestPool('pool-1');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '测活完成：正常 1，异常 1' })
    );

    // API error
    await act(async () => {
      await result.current.handleTestPool('pool-1');
    });
    expect(result.current.testingPoolId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Token service 502' })
    );
  });

  it('handles reset health, role probing (with/without no_access and empty summary), copy emails, and auth modal', async () => {
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain').mockResolvedValue(undefined);

    vi.spyOn(accountsApi, 'resetPoolHealth')
      .mockResolvedValueOnce({ ok: true, reset_count: 1 })
      .mockRejectedValueOnce(new Error('Reset failed'));

    vi.spyOn(accountsApi, 'probePoolRoles')
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        drives_probed: 1,
        roles: [],
        summary_by_drive: [
          {
            drive_id: 'drv-1',
            drive_name: 'Movies TD',
            manager: 1,
            content_manager: 2,
            contributor: 0,
            commenter: 0,
            viewer: 1,
            no_access: 2,
            error: 0,
          },
        ],
      })
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        drives_probed: 0,
        roles: [],
        summary_by_drive: [],
      })
      .mockRejectedValueOnce(new Error('Probe timeout'));

    vi.spyOn(accountsApi, 'getPoolSaEmails')
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        pool_name: '主力并发池',
        count: 0,
        emails: [],
        chunks: [],
      })
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        pool_name: '主力并发池',
        count: 1,
        emails: ['sa-1@proj.iam.gserviceaccount.com'],
        chunks: [['sa-1@proj.iam.gserviceaccount.com']],
      })
      .mockRejectedValueOnce(new Error('Emails fetch failed'));

    const { result } = renderHook(() => useAccountPools(makeParams()));

    // Reset health success & error
    await act(async () => {
      await result.current.handleResetPoolHealth(pool1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '已重置「主力并发池」内全部账号的冷却与异常状态',
      })
    );

    await act(async () => {
      await result.current.handleResetPoolHealth(pool1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Reset failed' })
    );

    // Probe roles with no_access > 0, empty summary, and error
    await act(async () => {
      await result.current.handleProbePoolRoles(pool1, 'drv-1');
    });
    expect(result.current.probingRolesPoolId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '权限检测完成（1 盘）：Movies TD：管理员 1 · 内容管理员 2 · 查看者 1 · 无权限 2',
      })
    );

    await act(async () => {
      await result.current.handleProbePoolRoles(pool1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '权限检测完成（0 盘）：已检测 0 个网盘' })
    );

    await act(async () => {
      await result.current.handleProbePoolRoles(pool1);
    });
    expect(result.current.probingRolesPoolId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Probe timeout' })
    );

    // Copy emails: empty, non-empty, error
    await act(async () => {
      await result.current.handleOpenCopyEmails(pool1);
    });
    expect(result.current.copyEmailsModal).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '号池「主力并发池」内没有 Service Account 成员',
      })
    );

    await act(async () => {
      await result.current.handleOpenCopyEmails(pool1);
    });
    expect(result.current.copyEmailsModal).toEqual({
      poolName: '主力并发池',
      emails: ['sa-1@proj.iam.gserviceaccount.com'],
    });
    expect(result.current.loadingCopyPoolId).toBe('');

    await act(async () => {
      await result.current.handleOpenCopyEmails(pool1);
    });
    expect(result.current.loadingCopyPoolId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Emails fetch failed' })
    );

    // Auth modal state helper
    act(() => {
      result.current.handleOpenAuthModal(pool1);
    });
    expect(result.current.authModalState).toEqual({ pool: pool1, initialTab: 'grant' });

    act(() => {
      result.current.handleOpenAuthModal(pool2, 'cleanup');
    });
    expect(result.current.authModalState).toEqual({ pool: pool2, initialTab: 'cleanup' });
  });

  it('aborts superseded handleOpenCopyEmails requests and preserves newer pool spinner and modal', async () => {
    const first = createDeferred<PoolSaEmailsResp>();
    const second = createDeferred<PoolSaEmailsResp>();
    const signals: (AbortSignal | undefined)[] = [];

    vi.spyOn(accountsApi, 'getPoolSaEmails').mockImplementation((_id, opts) => {
      signals.push(opts?.signal);
      return signals.length === 1 ? first.promise : second.promise;
    });

    const { result } = renderHook(() => useAccountPools(makeParams()));

    let req1!: Promise<void>;
    let req2!: Promise<void>;
    act(() => {
      req1 = result.current.handleOpenCopyEmails(pool1);
    });
    expect(result.current.loadingCopyPoolId).toBe('pool-1');
    expect(signals[0]?.aborted).toBe(false);

    act(() => {
      req2 = result.current.handleOpenCopyEmails(pool2);
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);
    expect(result.current.loadingCopyPoolId).toBe('pool-2');

    await act(async () => {
      first.resolve({
        pool_id: 'pool-1',
        pool_name: pool1.name,
        count: 1,
        emails: ['stale@proj.iam.gserviceaccount.com'],
        chunks: [['stale@proj.iam.gserviceaccount.com']],
      });
      await req1;
    });

    expect(result.current.loadingCopyPoolId).toBe('pool-2');
    expect(result.current.copyEmailsModal).toBeNull();

    await act(async () => {
      second.resolve({
        pool_id: 'pool-2',
        pool_name: pool2.name,
        count: 1,
        emails: ['fresh@proj.iam.gserviceaccount.com'],
        chunks: [['fresh@proj.iam.gserviceaccount.com']],
      });
      await req2;
    });

    expect(result.current.loadingCopyPoolId).toBe('');
    expect(result.current.copyEmailsModal).toEqual({
      poolName: pool2.name,
      emails: ['fresh@proj.iam.gserviceaccount.com'],
    });
    expect(getToasts()).toHaveLength(0);
  });

  it('aborts superseded handleTestPool requests and preserves newer pool spinner and report', async () => {
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const first = createDeferred<Awaited<ReturnType<typeof accountsApi.testPoolAccounts>>>();
    const second = createDeferred<Awaited<ReturnType<typeof accountsApi.testPoolAccounts>>>();
    const signals: (AbortSignal | undefined)[] = [];

    vi.spyOn(accountsApi, 'testPoolAccounts').mockImplementation((_id, opts) => {
      signals.push(opts?.signal);
      return signals.length === 1 ? first.promise : second.promise;
    });

    const { result } = renderHook(() => useAccountPools(makeParams()));

    let req1!: Promise<void>;
    let req2!: Promise<void>;
    act(() => {
      req1 = result.current.handleTestPool('pool-1');
    });
    expect(result.current.testingPoolId).toBe('pool-1');

    act(() => {
      req2 = result.current.handleTestPool('pool-2');
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(result.current.testingPoolId).toBe('pool-2');

    await act(async () => {
      first.resolve({ pool_id: 'pool-1', total: 1, ok_count: 0, results: [] });
      await req1;
    });

    expect(result.current.testingPoolId).toBe('pool-2');
    expect(result.current.testReports['pool-1']).toBeUndefined();
    expect(refreshSpy).not.toHaveBeenCalled();

    await act(async () => {
      second.resolve({ pool_id: 'pool-2', total: 2, ok_count: 2, results: [] });
      await req2;
    });

    expect(result.current.testingPoolId).toBe('');
    expect(result.current.testReports['pool-2']?.ok_count).toBe(2);
    expect(refreshSpy).toHaveBeenCalledTimes(1);
    expect(getToasts()).toHaveLength(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '测活完成：2 / 2 个账号令牌签发正常' })
    );
  });

  it('aborts superseded handleProbePoolRoles requests and suppresses post-unmount toasts', async () => {
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const first = createDeferred<Awaited<ReturnType<typeof accountsApi.probePoolRoles>>>();
    const second = createDeferred<Awaited<ReturnType<typeof accountsApi.probePoolRoles>>>();
    const third = createDeferred<Awaited<ReturnType<typeof accountsApi.probePoolRoles>>>();
    const signals: (AbortSignal | undefined)[] = [];

    vi.spyOn(accountsApi, 'probePoolRoles').mockImplementation((_id, _driveId, opts) => {
      signals.push(opts?.signal);
      if (signals.length === 1) return first.promise;
      if (signals.length === 2) return second.promise;
      return third.promise;
    });

    const { result, unmount } = renderHook(() => useAccountPools(makeParams()));

    let req1!: Promise<void>;
    let req2!: Promise<void>;
    act(() => {
      req1 = result.current.handleProbePoolRoles(pool1);
    });
    expect(result.current.probingRolesPoolId).toBe('pool-1');

    act(() => {
      req2 = result.current.handleProbePoolRoles(pool2);
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(result.current.probingRolesPoolId).toBe('pool-2');

    await act(async () => {
      first.reject(new Error('stale probe failure'));
      await req1;
    });

    expect(result.current.probingRolesPoolId).toBe('pool-2');
    expect(getToasts()).toHaveLength(0);

    await act(async () => {
      second.resolve({ pool_id: 'pool-2', drives_probed: 1, roles: [], summary_by_drive: [] });
      await req2;
    });

    expect(result.current.probingRolesPoolId).toBe('');
    expect(refreshSpy).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '权限检测完成（1 盘）：已检测 1 个网盘' })
    );

    let req3!: Promise<void>;
    act(() => {
      req3 = result.current.handleProbePoolRoles(pool1);
    });
    expect(signals[2]?.aborted).toBe(false);

    unmount();
    expect(signals[2]?.aborted).toBe(true);

    await act(async () => {
      third.reject(new Error('post-unmount probe failure'));
      await req3;
    });
    expect(getToasts()).toHaveLength(1);
  });

  it('notifies and clears busy flags when refreshAccountsDomain rejects after test or probe', async () => {
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockRejectedValueOnce(new Error('refresh after test failed'))
      .mockRejectedValueOnce(new Error('refresh after probe failed'));
    vi.spyOn(accountsApi, 'testPoolAccounts').mockResolvedValueOnce({
      pool_id: 'pool-1',
      total: 1,
      ok_count: 1,
      results: [],
    });
    vi.spyOn(accountsApi, 'probePoolRoles').mockResolvedValueOnce({
      pool_id: 'pool-1',
      drives_probed: 1,
      roles: [],
      summary_by_drive: [],
    });

    const { result } = renderHook(() => useAccountPools(makeParams()));

    await act(async () => {
      await result.current.handleTestPool('pool-1');
    });
    expect(result.current.testingPoolId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'refresh after test failed' })
    );

    await act(async () => {
      await result.current.handleProbePoolRoles(pool1);
    });
    expect(result.current.probingRolesPoolId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'refresh after probe failed' })
    );
  });

  it('guards handleRefreshAll against concurrent refreshes, surfaces errors, and suppresses post-unmount toasts', async () => {
    const first = createDeferred<void>();
    const second = createDeferred<void>();
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockReturnValueOnce(first.promise)
      .mockRejectedValueOnce(new Error('刷新接口超时'))
      .mockReturnValueOnce(second.promise);

    const { result, unmount } = renderHook(() => useAccountPools(makeParams()));

    let req1!: Promise<void>;
    act(() => {
      req1 = result.current.handleRefreshAll();
      void result.current.handleRefreshAll();
    });
    expect(refreshSpy).toHaveBeenCalledTimes(1);
    expect(result.current.refreshing).toBe(true);

    await act(async () => {
      first.resolve(undefined);
      await req1;
    });
    expect(result.current.refreshing).toBe(false);

    await act(async () => {
      await result.current.handleRefreshAll();
    });
    expect(result.current.refreshing).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '刷新接口超时' })
    );

    let req3!: Promise<void>;
    act(() => {
      req3 = result.current.handleRefreshAll();
    });
    unmount();
    await act(async () => {
      second.reject(new Error('unmounted refresh error'));
      await req3;
    });
    expect(getToasts()).toHaveLength(1);
  });
});
