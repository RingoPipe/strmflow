import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../api/auth';
import * as apiClient from '../api/client';
import * as activeJobsStore from '../stores/activeJobsStore';
import * as appDomainsStore from '../stores/appDomainsStore';
import * as overviewStore from '../stores/overviewStore';
import * as sessionResetRegistry from '../stores/sessionResetRegistry';
import * as sseLogStore from '../stores/sseLogStore';
import * as toastStore from '../stores/toastStore';
import type { ModuleTabKey } from '../types/common';
import { getJobPollIntervalMs } from './app-session/useSessionPolling';
import { useAppSession, type UseAppSessionOptions } from './useAppSession';

function makeOptions(overrides: Partial<UseAppSessionOptions> = {}): UseAppSessionOptions {
  return {
    activeTab: 'dashboard',
    hasConfig: true,
    hasUnsavedChanges: false,
    confirmLeave: vi.fn().mockResolvedValue(true),
    onResetUiState: vi.fn(),
    ...overrides,
  };
}

function stubStoresForSession() {
  const bootstrapSpy = vi
    .spyOn(appDomainsStore, 'bootstrapAll')
    .mockResolvedValue({ ok: true, aborted: false, unauthorized: false, error: null });
  const abortSpy = vi
    .spyOn(appDomainsStore, 'abortAppDomainRequests')
    .mockImplementation(() => undefined);
  const resetDomainsSpy = vi
    .spyOn(appDomainsStore, 'resetAppDomainsStore')
    .mockImplementation(() => undefined);
  const refreshOverviewSpy = vi
    .spyOn(appDomainsStore, 'refreshOverview')
    .mockResolvedValue(undefined);
  const refreshDomainsSpy = vi
    .spyOn(appDomainsStore, 'refreshDomains')
    .mockResolvedValue(undefined);
  const registerTriggerSpy = vi
    .spyOn(appDomainsStore, 'registerJobPollTrigger')
    .mockReturnValue(() => undefined);
  const pollJobsSpy = vi.spyOn(activeJobsStore, 'pollActiveJobs').mockResolvedValue(undefined);
  const resetJobsSpy = vi
    .spyOn(activeJobsStore, 'resetActiveJobsStore')
    .mockImplementation(() => undefined);
  const resetOverviewSpy = vi
    .spyOn(overviewStore, 'resetOverviewStore')
    .mockImplementation(() => undefined);
  const resetHandlersSpy = vi
    .spyOn(sessionResetRegistry, 'runSessionResetHandlers')
    .mockImplementation(() => undefined);
  const syncSseSpy = vi.spyOn(sseLogStore, 'syncSseConnection').mockImplementation(() => undefined);
  const clearSseSpy = vi.spyOn(sseLogStore, 'clearSseLogs').mockImplementation(() => undefined);
  const clearToastsSpy = vi.spyOn(toastStore, 'clearAllToasts').mockImplementation(() => undefined);

  return {
    bootstrapSpy,
    abortSpy,
    resetDomainsSpy,
    refreshOverviewSpy,
    refreshDomainsSpy,
    registerTriggerSpy,
    pollJobsSpy,
    resetJobsSpy,
    resetOverviewSpy,
    resetHandlersSpy,
    syncSseSpy,
    clearSseSpy,
    clearToastsSpy,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useAppSession', () => {
  it('bootstraps on mount, supports retry, syncs SSE, and cleans up on unmount', async () => {
    const spies = stubStoresForSession();
    const { result, unmount } = renderHook(() => useAppSession(makeOptions()));

    await act(async () => {
      await Promise.resolve();
    });

    expect(spies.bootstrapSpy).toHaveBeenCalledTimes(1);
    expect(result.current.authRequired).toBe(false);
    expect(result.current.pendingServerBuild).toBeNull();
    expect(spies.syncSseSpy).toHaveBeenCalledWith(true);
    expect(spies.registerTriggerSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      result.current.handleRetryBootstrap();
      await Promise.resolve();
    });
    expect(spies.bootstrapSpy).toHaveBeenCalledTimes(2);

    unmount();
    expect(spies.abortSpy).toHaveBeenCalledTimes(1);
    expect(spies.clearToastsSpy).toHaveBeenCalled();
    expect(spies.syncSseSpy).toHaveBeenLastCalledWith(false);
  });

  it('handles unauthorized events once and resets all stores and UI state', async () => {
    const spies = stubStoresForSession();
    let unauthorizedListener: (() => void) | null = null;
    vi.spyOn(apiClient, 'subscribeUnauthorized').mockImplementation((listener) => {
      unauthorizedListener = listener;
      return () => {
        unauthorizedListener = null;
      };
    });

    const onResetUiState = vi.fn();
    const { result } = renderHook(() => useAppSession(makeOptions({ onResetUiState })));

    await act(async () => {
      await Promise.resolve();
    });

    act(() => {
      unauthorizedListener?.();
    });

    expect(result.current.authRequired).toBe(true);
    expect(onResetUiState).toHaveBeenCalledTimes(1);
    expect(spies.resetDomainsSpy).toHaveBeenCalledTimes(1);
    expect(spies.resetOverviewSpy).toHaveBeenCalledTimes(1);
    expect(spies.resetJobsSpy).toHaveBeenCalledTimes(1);
    expect(spies.resetHandlersSpy).toHaveBeenCalledTimes(1);
    expect(spies.clearSseSpy).toHaveBeenCalledTimes(1);

    // Repeated unauthorized events while already authRequired are ignored
    act(() => {
      unauthorizedListener?.();
    });
    expect(onResetUiState).toHaveBeenCalledTimes(1);
  });

  it('auto-reloads on server build change when clean, or defers when unsaved changes exist', async () => {
    stubStoresForSession();
    let buildListener: ((nextBuild: string) => void) | null = null;
    vi.spyOn(apiClient, 'subscribeServerBuildChange').mockImplementation((listener) => {
      buildListener = listener;
      return () => {
        buildListener = null;
      };
    });
    const reloadSpy = vi
      .spyOn(apiClient, 'reloadForServerBuild')
      .mockImplementation(() => undefined);

    const { result, rerender } = renderHook(
      ({ hasUnsavedChanges }) => useAppSession(makeOptions({ hasUnsavedChanges })),
      { initialProps: { hasUnsavedChanges: true } }
    );

    act(() => {
      buildListener?.('v0.3.4');
    });
    expect(result.current.pendingServerBuild).toBe('v0.3.4');
    expect(reloadSpy).not.toHaveBeenCalled();

    rerender({ hasUnsavedChanges: false });
    act(() => {
      buildListener?.('v0.3.5');
      buildListener?.('v0.3.6');
    });
    expect(reloadSpy).toHaveBeenCalledTimes(1);
  });

  it('handles login success, unauthorized failure, generic failure, and aborted bootstrap', async () => {
    const spies = stubStoresForSession();
    const { result } = renderHook(() => useAppSession(makeOptions()));

    await act(async () => {
      await Promise.resolve();
    });

    spies.bootstrapSpy.mockResolvedValueOnce({
      ok: false,
      aborted: false,
      unauthorized: true,
      error: null,
    });
    await expect(result.current.handleLoginSuccess()).rejects.toThrow(
      '登录会话未生效，请检查浏览器 Cookie 或反向代理配置后重试'
    );

    spies.bootstrapSpy.mockResolvedValueOnce({
      ok: false,
      aborted: false,
      unauthorized: false,
      error: 'network down',
    });
    await expect(result.current.handleLoginSuccess()).rejects.toThrow('network down');

    spies.bootstrapSpy.mockResolvedValueOnce({
      ok: false,
      aborted: false,
      unauthorized: false,
      error: null,
    });
    await expect(result.current.handleLoginSuccess()).rejects.toThrow(
      '登录成功但初始化数据加载失败，请稍后重试'
    );

    spies.bootstrapSpy.mockResolvedValueOnce({
      ok: false,
      aborted: true,
      unauthorized: false,
      error: null,
    });
    await expect(result.current.handleLoginSuccess()).resolves.toBeUndefined();
  });

  it('respects confirmLeave cancellation, guards concurrent logouts, and tolerates logout API failures', async () => {
    stubStoresForSession();
    let resolveConfirm!: (allowed: boolean) => void;
    const confirmLeave = vi
      .fn()
      .mockResolvedValueOnce(false)
      .mockImplementationOnce(
        () =>
          new Promise<boolean>((resolve) => {
            resolveConfirm = resolve;
          })
      );
    const onResetUiState = vi.fn();
    const logoutSpy = vi
      .spyOn(authApi, 'logout')
      .mockRejectedValueOnce(new Error('already expired'));

    const { result } = renderHook(() =>
      useAppSession(makeOptions({ confirmLeave, onResetUiState }))
    );

    await act(async () => {
      await Promise.resolve();
    });

    await act(async () => {
      result.current.handleLogout();
      await Promise.resolve();
    });
    expect(logoutSpy).not.toHaveBeenCalled();
    expect(result.current.authRequired).toBe(false);

    await act(async () => {
      result.current.handleLogout();
      result.current.handleLogout();
      resolveConfirm(true);
      await Promise.resolve();
      await Promise.resolve();
    });
    expect(confirmLeave).toHaveBeenCalledTimes(2);
    expect(logoutSpy).toHaveBeenCalledTimes(1);
    expect(onResetUiState).toHaveBeenCalledTimes(1);
    expect(result.current.authRequired).toBe(true);
  });

  it('refreshes domains when active job polling reports completed jobs', async () => {
    const spies = stubStoresForSession();
    spies.pollJobsSpy.mockImplementation(async ({ onCompletedJobs }) => {
      onCompletedJobs?.(['sync']);
    });

    renderHook(() => useAppSession(makeOptions()));

    await act(async () => {
      await Promise.resolve();
    });

    expect(spies.pollJobsSpy).toHaveBeenCalled();
    expect(spies.refreshDomainsSpy).toHaveBeenCalled();
  });

  it('computes dynamic job poll interval based on active jobs', () => {
    const spy = vi.spyOn(activeJobsStore, 'getHasActiveJobs');
    spy.mockReturnValueOnce(true);
    expect(getJobPollIntervalMs()).toBe(2000);
    spy.mockReturnValueOnce(false);
    expect(getJobPollIntervalMs()).toBe(4000);
  });

  it('defers SSE and job polling until hasConfig is true and triggers job poll on activeTab changes', async () => {
    const spies = stubStoresForSession();
    const { rerender } = renderHook(
      ({ activeTab, hasConfig }: { activeTab: ModuleTabKey; hasConfig: boolean }) =>
        useAppSession(makeOptions({ activeTab, hasConfig })),
      { initialProps: { activeTab: 'dashboard' as ModuleTabKey, hasConfig: false } }
    );

    await act(async () => {
      await Promise.resolve();
    });
    expect(spies.syncSseSpy).toHaveBeenCalledWith(false);
    expect(spies.pollJobsSpy).not.toHaveBeenCalled();

    rerender({ activeTab: 'dashboard', hasConfig: true });
    await act(async () => {
      await Promise.resolve();
    });
    expect(spies.syncSseSpy).toHaveBeenLastCalledWith(true);
    expect(spies.pollJobsSpy).toHaveBeenCalledTimes(1);

    rerender({ activeTab: 'tasks', hasConfig: true });
    await act(async () => {
      await Promise.resolve();
    });
    expect(spies.pollJobsSpy).toHaveBeenCalledTimes(2);
  });

  it('completes successful logout, ignores unauthorized events while logging out, and clears pendingServerBuild', async () => {
    const spies = stubStoresForSession();
    let unauthorizedListener: (() => void) | null = null;
    let buildListener: ((nextBuild: string) => void) | null = null;
    vi.spyOn(apiClient, 'subscribeUnauthorized').mockImplementation((listener) => {
      unauthorizedListener = listener;
      return () => {
        unauthorizedListener = null;
      };
    });
    vi.spyOn(apiClient, 'subscribeServerBuildChange').mockImplementation((listener) => {
      buildListener = listener;
      return () => {
        buildListener = null;
      };
    });

    let resolveLogout!: (res: { ok: boolean }) => void;
    const logoutSpy = vi.spyOn(authApi, 'logout').mockImplementationOnce(
      () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveLogout = resolve;
        })
    );
    const onResetUiState = vi.fn();

    const { result } = renderHook(() =>
      useAppSession(makeOptions({ hasUnsavedChanges: true, onResetUiState }))
    );

    await act(async () => {
      await Promise.resolve();
    });

    act(() => {
      buildListener?.('v0.3.9');
    });
    expect(result.current.pendingServerBuild).toBe('v0.3.9');

    await act(async () => {
      result.current.handleLogout();
      await Promise.resolve();
    });
    expect(logoutSpy).toHaveBeenCalledTimes(1);
    expect(spies.syncSseSpy).toHaveBeenLastCalledWith(false);

    // Unauthorized events arriving while logout is in-flight must not trigger an extra reset.
    act(() => {
      unauthorizedListener?.();
    });
    expect(onResetUiState).not.toHaveBeenCalled();

    await act(async () => {
      resolveLogout({ ok: true });
      await Promise.resolve();
    });

    expect(result.current.authRequired).toBe(true);
    expect(result.current.pendingServerBuild).toBeNull();
    expect(onResetUiState).toHaveBeenCalledTimes(1);
  });

  it('ignores stale bootstrap resolution after unauthorized reset or unmount', async () => {
    const spies = stubStoresForSession();
    let unauthorizedListener: (() => void) | null = null;
    vi.spyOn(apiClient, 'subscribeUnauthorized').mockImplementation((listener) => {
      unauthorizedListener = listener;
      return () => {
        unauthorizedListener = null;
      };
    });

    let resolveBootstrap!: (val: {
      ok: boolean;
      aborted: boolean;
      unauthorized: boolean;
      error: string | null;
    }) => void;
    spies.bootstrapSpy.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveBootstrap = resolve;
        })
    );

    const { result, unmount } = renderHook(() => useAppSession(makeOptions()));

    act(() => {
      unauthorizedListener?.();
    });
    expect(result.current.authRequired).toBe(true);

    await act(async () => {
      resolveBootstrap({ ok: true, aborted: false, unauthorized: false, error: null });
      await Promise.resolve();
    });
    expect(result.current.authRequired).toBe(true);

    unmount();
  });

  it('ignores stale earlier bootstrap resolution when a newer bootstrap supersedes it', async () => {
    const spies = stubStoresForSession();
    let unauthorizedListener: (() => void) | null = null;
    vi.spyOn(apiClient, 'subscribeUnauthorized').mockImplementation((listener) => {
      unauthorizedListener = listener;
      return () => {
        unauthorizedListener = null;
      };
    });

    type BootstrapRes = {
      ok: boolean;
      aborted: boolean;
      unauthorized: boolean;
      error: string | null;
    };
    const resolvers: Array<(val: BootstrapRes) => void> = [];
    spies.bootstrapSpy.mockImplementation(
      () =>
        new Promise<BootstrapRes>((resolve) => {
          resolvers.push(resolve);
        })
    );

    const { result } = renderHook(() => useAppSession(makeOptions()));

    act(() => {
      unauthorizedListener?.();
    });
    expect(result.current.authRequired).toBe(true);

    // Start two overlapping retries; the second fails and the first later resolves ok.
    act(() => {
      result.current.handleRetryBootstrap();
      result.current.handleRetryBootstrap();
    });
    expect(resolvers).toHaveLength(3);

    await act(async () => {
      resolvers[2]({ ok: false, aborted: false, unauthorized: true, error: null });
      resolvers[1]({ ok: true, aborted: false, unauthorized: false, error: null });
      await Promise.resolve();
    });

    expect(result.current.authRequired).toBe(true);
  });

  it('aborts in-flight domain requests on logout, ignores retry while logging out, and survives confirmLeave rejection', async () => {
    const spies = stubStoresForSession();
    const confirmLeave = vi
      .fn<() => Promise<boolean>>()
      .mockRejectedValueOnce(new Error('dialog failed'))
      .mockResolvedValueOnce(true);

    let resolveLogout!: (res: { ok: boolean }) => void;
    vi.spyOn(authApi, 'logout').mockImplementationOnce(
      () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveLogout = resolve;
        })
    );

    const { result } = renderHook(() => useAppSession(makeOptions({ confirmLeave })));

    await act(async () => {
      await Promise.resolve();
    });

    // Rejected confirmLeave must not hang logoutInFlight or leave authRequired set.
    await act(async () => {
      result.current.handleLogout();
      await Promise.resolve();
    });
    expect(result.current.authRequired).toBe(false);

    // Next logout proceeds, aborts domain requests immediately, and blocks retry bootstrap.
    const bootstrapCountBefore = spies.bootstrapSpy.mock.calls.length;
    await act(async () => {
      result.current.handleLogout();
      await Promise.resolve();
    });
    expect(spies.abortSpy).toHaveBeenCalledTimes(1);

    act(() => {
      result.current.handleRetryBootstrap();
    });
    expect(spies.bootstrapSpy).toHaveBeenCalledTimes(bootstrapCountBefore);

    await act(async () => {
      resolveLogout({ ok: true });
      await Promise.resolve();
    });
    expect(result.current.authRequired).toBe(true);
  });

  it('ignores completed-job refresh when polling is disabled or domains are empty, and ignores blank server builds', async () => {
    const spies = stubStoresForSession();
    let buildListener: ((nextBuild: string) => void) | null = null;
    vi.spyOn(apiClient, 'subscribeServerBuildChange').mockImplementation((listener) => {
      buildListener = listener;
      return () => {
        buildListener = null;
      };
    });
    const reloadSpy = vi
      .spyOn(apiClient, 'reloadForServerBuild')
      .mockImplementation(() => undefined);

    let capturedOnCompleted: ((kinds: string[]) => void) | undefined;
    spies.pollJobsSpy.mockImplementation(async ({ onCompletedJobs }) => {
      capturedOnCompleted = onCompletedJobs;
    });
    vi.spyOn(appDomainsStore, 'domainsForCompletedJobs').mockReturnValueOnce([]);

    const { result, rerender } = renderHook(
      ({ hasConfig }) => useAppSession(makeOptions({ hasConfig, hasUnsavedChanges: true })),
      { initialProps: { hasConfig: true } }
    );

    await act(async () => {
      await Promise.resolve();
    });

    // Empty domains list skips refreshDomains.
    capturedOnCompleted?.(['unknown']);
    expect(spies.refreshDomainsSpy).not.toHaveBeenCalled();

    // Disabling polling blocks late onCompletedJobs callbacks.
    rerender({ hasConfig: false });
    capturedOnCompleted?.(['sync']);
    expect(spies.refreshDomainsSpy).not.toHaveBeenCalled();

    // Blank build IDs are ignored.
    act(() => {
      buildListener?.('   ');
    });
    expect(result.current.pendingServerBuild).toBeNull();
    expect(reloadSpy).not.toHaveBeenCalled();
  });

  it('isolates throwing store resets so remaining session cleanup still executes', async () => {
    const spies = stubStoresForSession();
    let unauthorizedListener: (() => void) | null = null;
    vi.spyOn(apiClient, 'subscribeUnauthorized').mockImplementation((listener) => {
      unauthorizedListener = listener;
      return () => {
        unauthorizedListener = null;
      };
    });

    spies.clearSseSpy.mockImplementationOnce(() => {
      throw new Error('sse cleanup boom');
    });
    spies.abortSpy.mockImplementationOnce(() => {
      throw new Error('abort boom');
    });

    const onResetUiState = vi.fn();
    const { result, unmount } = renderHook(() => useAppSession(makeOptions({ onResetUiState })));

    await act(async () => {
      await Promise.resolve();
    });

    act(() => {
      unauthorizedListener?.();
    });

    expect(result.current.authRequired).toBe(true);
    expect(spies.resetDomainsSpy).toHaveBeenCalledTimes(1);
    expect(spies.resetOverviewSpy).toHaveBeenCalledTimes(1);
    expect(spies.resetJobsSpy).toHaveBeenCalledTimes(1);
    expect(spies.resetHandlersSpy).toHaveBeenCalledTimes(1);
    expect(onResetUiState).toHaveBeenCalledTimes(1);

    expect(() => unmount()).not.toThrow();
    expect(spies.clearToastsSpy).toHaveBeenCalled();
  });
});
