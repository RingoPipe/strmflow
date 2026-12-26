import React from 'react';
import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { accountsApi } from '../../../api/accounts';
import { ApiError } from '../../../api/client';
import { drivesApi } from '../../../api/drives';
import * as appDomainsStore from '../../../stores/appDomainsStore';
import { getToasts } from '../../../stores/toastStore';
import { makeAccount, makeDrive } from '../../../test/fixtures';
import { ConfirmContext, type ConfirmFn } from '../../ui/confirmContext';
import { useAccountListActions } from './useAccountListActions';

function createDeferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

function makeWrapper(confirmFn: ConfirmFn = vi.fn().mockResolvedValue(true)) {
  return function Wrapper({ children }: { children: React.ReactNode }) {
    return React.createElement(ConfirmContext.Provider, { value: confirmFn }, children);
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useAccountListActions', () => {
  it('ignores stale overlapping discoverDrives responses and preserves latest busyAccountId', async () => {
    const first = createDeferred<{
      email: string;
      shared_drives: Array<{ id: string; name: string }>;
    }>();
    const second = createDeferred<{
      email: string;
      shared_drives: Array<{ id: string; name: string }>;
    }>();

    const discoverSpy = vi
      .spyOn(accountsApi, 'discoverDrives')
      .mockReturnValueOnce(first.promise)
      .mockReturnValueOnce(second.promise);
    const onDiscoveredDrives = vi.fn();

    const { result } = renderHook(() => useAccountListActions({ onDiscoveredDrives }), {
      wrapper: makeWrapper(),
    });

    let p1!: Promise<void>;
    let p2!: Promise<void>;
    act(() => {
      p1 = result.current.handleScanDrives('acc-1');
    });
    expect(result.current.busyAccountId).toBe('acc-1');

    act(() => {
      p2 = result.current.handleScanDrives('acc-2');
    });
    expect(result.current.busyAccountId).toBe('acc-2');

    // First scan resolves after second started — must be ignored and must not clear busyAccountId.
    await act(async () => {
      first.resolve({ email: 'stale@example.com', shared_drives: [] });
      await p1;
    });
    expect(onDiscoveredDrives).not.toHaveBeenCalled();
    expect(result.current.busyAccountId).toBe('acc-2');

    // Latest scan resolves — delivers result and clears busyAccountId.
    await act(async () => {
      second.resolve({
        email: 'latest@example.com',
        shared_drives: [{ id: 'td-2', name: 'Latest' }],
      });
      await p2;
    });
    expect(discoverSpy).toHaveBeenCalledTimes(2);
    expect(onDiscoveredDrives).toHaveBeenCalledTimes(1);
    expect(onDiscoveredDrives).toHaveBeenCalledWith({
      accountId: 'acc-2',
      email: 'latest@example.com',
      shared_drives: [{ id: 'td-2', name: 'Latest' }],
    });
    expect(result.current.busyAccountId).toBe('');
  });

  it('does not invoke callbacks or mutate after unmount while scan or confirm dialog is pending', async () => {
    const scanDeferred = createDeferred<{
      email: string;
      shared_drives: Array<{ id: string; name: string }>;
    }>();
    vi.spyOn(accountsApi, 'discoverDrives').mockReturnValueOnce(scanDeferred.promise);

    const confirmDeferred = createDeferred<boolean>();
    const confirmFn = vi.fn().mockReturnValueOnce(confirmDeferred.promise);
    const deleteAccountSpy = vi.spyOn(accountsApi, 'deleteAccount').mockResolvedValue({ ok: true });
    const onDiscoveredDrives = vi.fn();
    const account = makeAccount({ id: 'acc-unmount', name: 'Unmount Test' });

    const { result, unmount } = renderHook(() => useAccountListActions({ onDiscoveredDrives }), {
      wrapper: makeWrapper(confirmFn),
    });

    let scanPromise!: Promise<void>;
    let deletePromise!: Promise<void>;
    act(() => {
      scanPromise = result.current.handleScanDrives('acc-unmount');
      deletePromise = result.current.handleDeleteAccount(account);
    });

    unmount();

    await act(async () => {
      scanDeferred.resolve({ email: 'late@example.com', shared_drives: [] });
      confirmDeferred.resolve(true);
      await Promise.all([scanPromise, deletePromise]);
    });

    expect(onDiscoveredDrives).not.toHaveBeenCalled();
    expect(deleteAccountSpy).not.toHaveBeenCalled();
  });

  it('deduplicates concurrent mutations for the same account action', async () => {
    const resetDeferred = createDeferred<{ ok: boolean }>();
    const resetSpy = vi
      .spyOn(accountsApi, 'resetAccountHealth')
      .mockReturnValueOnce(resetDeferred.promise);
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshAccountsDomain')
      .mockResolvedValue(undefined);
    const account = makeAccount({ id: 'acc-dup', name: 'Dup Account' });

    const { result } = renderHook(() => useAccountListActions({ onDiscoveredDrives: vi.fn() }), {
      wrapper: makeWrapper(),
    });

    let p1!: Promise<void>;
    let p2!: Promise<void>;
    act(() => {
      p1 = result.current.handleResetHealth(account);
      p2 = result.current.handleResetHealth(account);
    });

    expect(resetSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      resetDeferred.resolve({ ok: true });
      await Promise.all([p1, p2]);
    });
    expect(refreshSpy).toHaveBeenCalledTimes(1);
  });

  it('suppresses error toasts for AbortError and UnauthorizedError on scan and drive mutations', async () => {
    const abortErr = new DOMException('Aborted', 'AbortError');
    const unauthorizedErr = new ApiError('unauthorized', 401);

    vi.spyOn(accountsApi, 'discoverDrives').mockRejectedValueOnce(abortErr);
    vi.spyOn(drivesApi, 'saveDrive').mockRejectedValueOnce(unauthorizedErr);
    vi.spyOn(drivesApi, 'deleteDrive').mockRejectedValueOnce(abortErr);

    const beforeCount = getToasts().length;
    const { result } = renderHook(() => useAccountListActions({ onDiscoveredDrives: vi.fn() }), {
      wrapper: makeWrapper(),
    });

    await act(async () => {
      await result.current.handleScanDrives('acc-abort');
      await result.current.handleAddPersonalDrive('acc-unauth');
      await result.current.handleRemovePersonalDrive(
        makeDrive({ drive_id: 'root', account_id: 'acc-abort', is_team_drive: false })
      );
    });

    expect(getToasts().length).toBe(beforeCount);
    expect(result.current.busyAccountId).toBe('');
  });

  it('aborts superseded discoverDrives requests and aborts in-flight scan on unmount', async () => {
    const signals: AbortSignal[] = [];
    const first = createDeferred<{
      email: string;
      shared_drives: Array<{ id: string; name: string }>;
    }>();
    const second = createDeferred<{
      email: string;
      shared_drives: Array<{ id: string; name: string }>;
    }>();

    vi.spyOn(accountsApi, 'discoverDrives')
      .mockImplementationOnce((_id, opts) => {
        if (opts?.signal) signals.push(opts.signal);
        return first.promise;
      })
      .mockImplementationOnce((_id, opts) => {
        if (opts?.signal) signals.push(opts.signal);
        return second.promise;
      });

    const { result, unmount } = renderHook(
      () => useAccountListActions({ onDiscoveredDrives: vi.fn() }),
      { wrapper: makeWrapper() }
    );

    let p1!: Promise<void>;
    let p2!: Promise<void>;
    act(() => {
      p1 = result.current.handleScanDrives('acc-1');
    });
    expect(signals[0]?.aborted).toBe(false);

    act(() => {
      p2 = result.current.handleScanDrives('acc-2');
    });
    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);

    unmount();
    expect(signals[1]?.aborted).toBe(true);

    await act(async () => {
      first.reject(new DOMException('Aborted', 'AbortError'));
      second.reject(new DOMException('Aborted', 'AbortError'));
      await Promise.all([p1, p2]);
    });
  });

  it('redacts sensitive tokens from error toasts and suppresses error toasts after unmount', async () => {
    const failedMutation = createDeferred<{ ok: boolean }>();
    vi.spyOn(accountsApi, 'discoverDrives').mockRejectedValueOnce(
      new Error(
        'Exchange failed at http://localhost:8686/cb?code=4/secret-code&state=s1 with client_secret=GOCSPX-topsecret and Bearer ya29.secret-token'
      )
    );
    vi.spyOn(accountsApi, 'resetAccountHealth').mockReturnValueOnce(failedMutation.promise);

    const { result, unmount } = renderHook(
      () => useAccountListActions({ onDiscoveredDrives: vi.fn() }),
      { wrapper: makeWrapper() }
    );

    await act(async () => {
      await result.current.handleScanDrives('acc-leak');
    });

    const latestToast = getToasts().at(-1);
    expect(latestToast?.type).toBe('error');
    expect(latestToast?.text).toContain('code=***');
    expect(latestToast?.text).toContain('Bearer ***');
    expect(latestToast?.text).not.toContain('4/secret-code');
    expect(latestToast?.text).not.toContain('GOCSPX-topsecret');
    expect(latestToast?.text).not.toContain('ya29.secret-token');

    const countBeforeUnmount = getToasts().length;
    let resetPromise!: Promise<void>;
    act(() => {
      resetPromise = result.current.handleResetHealth(makeAccount({ id: 'acc-late-err' }));
    });
    unmount();

    await act(async () => {
      failedMutation.reject(new Error('late failure after unmount'));
      await resetPromise;
    });
    expect(getToasts().length).toBe(countBeforeUnmount);
  });

  it('scopes personal drive removal exclusivity per account rather than globally by root drive_id', async () => {
    const firstDelete = createDeferred<{ ok: boolean }>();
    const secondDelete = createDeferred<{ ok: boolean }>();
    const deleteDriveSpy = vi
      .spyOn(drivesApi, 'deleteDrive')
      .mockReturnValueOnce(firstDelete.promise)
      .mockReturnValueOnce(secondDelete.promise);
    vi.spyOn(appDomainsStore, 'refreshAccountsDomain').mockResolvedValue(undefined);

    const { result } = renderHook(() => useAccountListActions({ onDiscoveredDrives: vi.fn() }), {
      wrapper: makeWrapper(),
    });

    const driveA = makeDrive({ drive_id: 'root', account_id: 'acc-a', is_team_drive: false });
    const driveB = makeDrive({ drive_id: 'root', account_id: 'acc-b', is_team_drive: false });

    let pA1!: Promise<void>;
    let pA2!: Promise<void>;
    let pB!: Promise<void>;
    await act(async () => {
      pA1 = result.current.handleRemovePersonalDrive(driveA);
      pA2 = result.current.handleRemovePersonalDrive(driveA);
      pB = result.current.handleRemovePersonalDrive(driveB);
      await Promise.resolve();
    });

    expect(deleteDriveSpy).toHaveBeenCalledTimes(2);

    await act(async () => {
      firstDelete.resolve({ ok: true });
      secondDelete.resolve({ ok: true });
      await Promise.all([pA1, pA2, pB]);
    });
  });
});
