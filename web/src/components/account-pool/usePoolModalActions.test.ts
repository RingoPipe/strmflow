import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../api/accounts';
import { getToasts } from '../../stores/toastStore';
import { makePool } from '../../test/fixtures';
import type { PoolSaEmailsResp } from '../../types/accounts';
import { usePoolModalActions } from './usePoolModalActions';

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('usePoolModalActions', () => {
  it('manages auth modal initial tabs and auditing pool state', () => {
    const pool = makePool({ id: 'pool-1', name: '主力池' });
    const { result } = renderHook(() => usePoolModalActions());

    act(() => {
      result.current.handleOpenAuthModal(pool);
    });
    expect(result.current.authModalState).toEqual({ pool, initialTab: 'grant' });

    act(() => {
      result.current.handleOpenAuthModal(pool, 'cleanup');
    });
    expect(result.current.authModalState).toEqual({ pool, initialTab: 'cleanup' });

    act(() => {
      result.current.setAuditingPool(pool);
    });
    expect(result.current.auditingPool).toEqual(pool);
  });

  it('handles empty SA list, populated SA list, API error, and superseded requests', async () => {
    const pool1 = makePool({ id: 'pool-1', name: '池 A' });
    const pool2 = makePool({ id: 'pool-2', name: '池 B' });
    const first = createDeferred<PoolSaEmailsResp>();
    const second = createDeferred<PoolSaEmailsResp>();

    const spy = vi
      .spyOn(accountsApi, 'getPoolSaEmails')
      .mockResolvedValueOnce({
        pool_id: 'pool-1',
        pool_name: '池 A',
        count: 0,
        emails: [],
        chunks: [],
      })
      .mockRejectedValueOnce(new Error('接口不可用'))
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);

    const { result } = renderHook(() => usePoolModalActions());

    await act(async () => {
      await result.current.handleOpenCopyEmails(pool1);
    });
    expect(result.current.copyEmailsModal).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '号池「池 A」内没有 Service Account 成员' })
    );

    await act(async () => {
      await result.current.handleOpenCopyEmails(pool1);
    });
    expect(result.current.loadingCopyPoolId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '接口不可用' })
    );

    let req1!: Promise<void>;
    let req2!: Promise<void>;
    act(() => {
      req1 = result.current.handleOpenCopyEmails(pool1);
    });
    expect(result.current.loadingCopyPoolId).toBe('pool-1');

    act(() => {
      req2 = result.current.handleOpenCopyEmails(pool2);
    });
    expect(result.current.loadingCopyPoolId).toBe('pool-2');

    await act(async () => {
      first.resolve({
        pool_id: 'pool-1',
        pool_name: '池 A',
        count: 1,
        emails: ['stale@proj.iam.gserviceaccount.com'],
        chunks: [['stale@proj.iam.gserviceaccount.com']],
      });
      await req1;
    });
    expect(result.current.copyEmailsModal).toBeNull();
    expect(result.current.loadingCopyPoolId).toBe('pool-2');

    await act(async () => {
      second.resolve({
        pool_id: 'pool-2',
        pool_name: '池 B',
        count: 1,
        emails: ['fresh@proj.iam.gserviceaccount.com'],
        chunks: [['fresh@proj.iam.gserviceaccount.com']],
      });
      await req2;
    });
    expect(spy).toHaveBeenCalledTimes(4);
    expect(result.current.loadingCopyPoolId).toBe('');
    expect(result.current.copyEmailsModal).toEqual({
      poolName: '池 B',
      emails: ['fresh@proj.iam.gserviceaccount.com'],
    });
  });

  it('ignores duplicate same-pool copy requests and uses fallback error text for non-Error failures', async () => {
    const pool = makePool({ id: 'pool-dup', name: '防重入邮箱池' });
    const deferred = createDeferred<PoolSaEmailsResp>();
    const spy = vi
      .spyOn(accountsApi, 'getPoolSaEmails')
      .mockReturnValueOnce(deferred.promise)
      .mockRejectedValueOnce(null);

    const { result } = renderHook(() => usePoolModalActions());

    let req!: Promise<void>;
    act(() => {
      req = result.current.handleOpenCopyEmails(pool);
      void result.current.handleOpenCopyEmails(pool);
    });
    expect(spy).toHaveBeenCalledTimes(1);
    expect(result.current.loadingCopyPoolId).toBe('pool-dup');

    await act(async () => {
      deferred.resolve({
        pool_id: 'pool-dup',
        pool_name: pool.name,
        count: 1,
        emails: ['sa@proj.iam.gserviceaccount.com'],
        chunks: [['sa@proj.iam.gserviceaccount.com']],
      });
      await req;
    });
    expect(result.current.loadingCopyPoolId).toBe('');

    await act(async () => {
      await result.current.handleOpenCopyEmails(pool);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '加载 SA 邮箱失败' })
    );
  });
});
