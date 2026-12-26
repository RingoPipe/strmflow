import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  abortAppDomainRequests,
  bootstrapAll,
  refreshAccountsAndPools,
  refreshAccountsDomain,
  refreshApprovals,
  refreshApprovalsDomain,
  refreshConfig,
  refreshDashboardDomain,
  refreshDomains,
  refreshDrives,
  refreshDrivesDomain,
  refreshFilesDomain,
  refreshOverview,
  refreshTasks,
  refreshTasksDomain,
  registerJobPollTrigger,
  resetAppDomainsStore,
  saveAppConfig,
  setAppConfig,
  setAppDomainsStateForTest,
  triggerJobPoll,
  useAccountsDomain,
  useAppConfig,
  useAppDomainCounts,
  useApprovals,
  useBootstrapState,
  useDrives,
  useTasks,
} from './appDomainsStore';
import {
  installFetchRouter,
  jsonResponse,
  makeConfig,
  makeDrive,
  makeOverview,
  makeTask,
} from '../test/fixtures';
import { fetchMock } from '../test/setup';
import { getToasts, resetToastStore } from './toastStore';

describe('appDomainsStore', () => {
  it('exposes granular referentially stable snapshots and resets cleanly', () => {
    const config = makeConfig();
    const drive = makeDrive();
    const task = makeTask();

    const { result: configHook } = renderHook(() => useAppConfig());
    const { result: drivesHook } = renderHook(() => useDrives());
    const { result: tasksHook } = renderHook(() => useTasks());
    const { result: accountsHook } = renderHook(() => useAccountsDomain());
    const { result: approvalsHook } = renderHook(() => useApprovals());
    const { result: countsHook } = renderHook(() => useAppDomainCounts());
    const { result: bootstrapHook } = renderHook(() => useBootstrapState());

    expect(configHook.current).toBeNull();
    expect(drivesHook.current).toEqual([]);
    expect(tasksHook.current).toEqual([]);
    expect(accountsHook.current.accounts).toEqual([]);
    expect(approvalsHook.current).toEqual([]);
    expect(countsHook.current).toEqual({
      accountCount: 0,
      driveCount: 0,
      taskCount: 0,
      approvalCount: 0,
    });

    const initialAccountsSnapshot = accountsHook.current;

    act(() => {
      setAppDomainsStateForTest({
        config,
        drives: [drive],
        tasks: [task],
      });
    });

    expect(configHook.current).toBe(config);
    expect(drivesHook.current).toEqual([drive]);
    expect(tasksHook.current).toEqual([task]);
    expect(accountsHook.current).toBe(initialAccountsSnapshot);
    expect(countsHook.current).toEqual({
      accountCount: 0,
      driveCount: 1,
      taskCount: 1,
      approvalCount: 0,
    });
    expect(bootstrapHook.current.config).toBe(config);

    act(() => {
      setAppConfig((prev) =>
        prev ? { ...prev, server: { ...prev.server, debounce_seconds: 9 } } : null
      );
    });
    expect(configHook.current?.server.debounce_seconds).toBe(9);

    act(() => {
      resetAppDomainsStore();
    });

    expect(configHook.current).toBeNull();
    expect(drivesHook.current).toEqual([]);
    expect(tasksHook.current).toEqual([]);
    expect(countsHook.current.driveCount).toBe(0);
  });

  it('registers, invokes, and unregisters the module-level job poll trigger', () => {
    const handler = vi.fn();
    const unregister = registerJobPollTrigger(handler);

    triggerJobPoll();
    expect(handler).toHaveBeenCalledTimes(1);

    // Session reset must preserve the mounted shell's trigger registration
    resetAppDomainsStore();
    triggerJobPoll();
    expect(handler).toHaveBeenCalledTimes(2);

    unregister();
    triggerJobPoll();
    expect(handler).toHaveBeenCalledTimes(2);
  });

  describe('bootstrap and domain refreshers', () => {
    beforeEach(() => {
      resetAppDomainsStore();
      resetToastStore();
    });

    afterEach(() => {
      resetAppDomainsStore();
      resetToastStore();
    });

    it('bootstraps all domains, reports partial failures as degraded toast, and handles config/401/abort failures', async () => {
      const config = makeConfig();
      const drive = makeDrive();
      const task = makeTask();
      const overview = makeOverview();

      installFetchRouter({
        'GET /api/overview': () => overview,
        'GET /api/config': () => config,
        'GET /api/accounts': () => [],
        'GET /api/accounts/pools': () => ({ pools: [], health: [], drive_roles: [] }),
        'GET /api/drives': () => [drive],
        'GET /api/tasks': () => [task],
        'GET /api/approvals': () => [],
        'GET /api/logs': () => [],
      });

      const okRes = await bootstrapAll();
      expect(okRes).toEqual({ ok: true, error: null, unauthorized: false, aborted: false });

      // Partial domain failures still succeed but emit a degraded toast
      installFetchRouter({
        'GET /api/overview': () => jsonResponse({ error: 'ov err' }, 500),
        'GET /api/config': () => config,
        'GET /api/accounts': () => jsonResponse({ error: 'acc err' }, 500),
        'GET /api/accounts/pools': () => jsonResponse({ error: 'pool err' }, 500),
        'GET /api/drives': () => jsonResponse({ error: 'drv err' }, 500),
        'GET /api/tasks': () => jsonResponse({ error: 'task err' }, 500),
        'GET /api/approvals': () => jsonResponse({ error: 'app err' }, 500),
        'GET /api/logs': () => jsonResponse({ error: 'log err' }, 500),
      });

      const partialRes = await bootstrapAll();
      expect(partialRes.ok).toBe(true);
      expect(getToasts().some((t) => t.text.includes('部分数据加载失败'))).toBe(true);

      // Config failure sets bootstrapError
      installFetchRouter({
        'GET /api/overview': () => overview,
        'GET /api/config': () => jsonResponse({ error: 'config broken' }, 500),
        'GET /api/accounts': () => [],
        'GET /api/accounts/pools': () => ({ pools: [], health: [], drive_roles: [] }),
        'GET /api/drives': () => [],
        'GET /api/tasks': () => [],
        'GET /api/approvals': () => [],
        'GET /api/logs': () => [],
      });

      const cfgErrRes = await bootstrapAll();
      expect(cfgErrRes.ok).toBe(false);
      expect(cfgErrRes.error).toContain('config broken');

      // 401 unauthorized returns unauthorized: true
      installFetchRouter({
        'GET /api/overview': () => jsonResponse({ error: 'unauth' }, 401),
        'GET /api/config': () => config,
        'GET /api/accounts': () => [],
        'GET /api/accounts/pools': () => ({ pools: [], health: [], drive_roles: [] }),
        'GET /api/drives': () => [],
        'GET /api/tasks': () => [],
        'GET /api/approvals': () => [],
        'GET /api/logs': () => [],
      });

      const unauthRes = await bootstrapAll();
      expect(unauthRes).toEqual({ ok: false, error: null, unauthorized: true, aborted: false });

      // Pre-aborted external signal returns aborted: true
      const abortCtrl = new AbortController();
      abortCtrl.abort();
      const abortedRes = await bootstrapAll(abortCtrl.signal);
      expect(abortedRes).toEqual({ ok: false, error: null, unauthorized: false, aborted: true });
    });

    it('refreshes individual and composite domains, saves config, and handles errors and external aborts', async () => {
      const config = makeConfig();
      const overview = makeOverview();
      const drive = makeDrive();
      const task = makeTask();

      const calls = installFetchRouter({
        'GET /api/overview': () => overview,
        'GET /api/config': () => config,
        'PUT /api/config': () => config,
        'GET /api/accounts': () => [],
        'GET /api/accounts/pools': () => ({ pools: [], health: [], drive_roles: [] }),
        'GET /api/drives': () => [drive],
        'GET /api/tasks': () => [task],
        'GET /api/approvals': () => [],
      });

      await refreshConfig();
      const saved = await saveAppConfig(config);
      expect(saved).toEqual(config);

      // setAppConfig with same reference is a no-op
      setAppConfig((prev) => prev);

      await refreshDashboardDomain();
      await refreshAccountsDomain();
      await refreshDrivesDomain(['config']);
      await refreshFilesDomain();
      await refreshTasksDomain();
      await refreshApprovalsDomain();
      await refreshDomains([
        'overview',
        'overview',
        'config',
        'accounts',
        'drives',
        'tasks',
        'approvals',
      ]);

      expect(calls.some((c) => c.url === '/api/config' && c.method === 'PUT')).toBe(true);
      expect(calls.some((c) => c.url === '/api/drives')).toBe(true);
      expect(calls.some((c) => c.url === '/api/tasks')).toBe(true);
      expect(calls.some((c) => c.url === '/api/approvals')).toBe(true);

      // Error handling on each domain refresher emits error toasts; overview errors are throttled
      installFetchRouter({
        'GET /api/overview': () => jsonResponse({ error: 'ov down' }, 500),
        'GET /api/config': () => jsonResponse({ error: 'cfg down' }, 500),
        'GET /api/accounts': () => jsonResponse({ error: 'acc down' }, 500),
        'GET /api/accounts/pools': () => jsonResponse({ error: 'pool down' }, 500),
        'GET /api/drives': () => jsonResponse({ error: 'drv down' }, 500),
        'GET /api/tasks': () => jsonResponse({ error: 'tsk down' }, 500),
        'GET /api/approvals': () => jsonResponse({ error: 'app down' }, 500),
      });

      resetToastStore();
      await refreshOverview();
      await refreshOverview();
      // Throttled: second identical overview error within cooldown should not increment repeatCount
      const ovToasts = getToasts().filter((t) => t.text.includes('刷新概览数据失败'));
      expect(ovToasts).toHaveLength(1);
      expect(ovToasts[0].repeatCount).toBe(1);

      await refreshConfig();
      await refreshAccountsAndPools();
      await refreshDrives();
      await refreshTasks();
      await refreshApprovals();
      expect(getToasts().length).toBeGreaterThan(0);

      // External signal abort mid-flight and abortAppDomainRequests cancel in-flight calls cleanly
      const extCtrl = new AbortController();
      let capturedSignal: AbortSignal | undefined;
      fetchMock.mockImplementationOnce((_input, init) => {
        capturedSignal = init?.signal ?? undefined;
        return new Promise(() => {});
      });
      const pendingOverview = refreshOverview(extCtrl.signal);
      expect(capturedSignal?.aborted).toBe(false);
      extCtrl.abort();
      expect(capturedSignal?.aborted).toBe(true);
      abortAppDomainRequests();
      await Promise.race([pendingOverview, Promise.resolve()]);
    });

    it('invalidates an in-flight refreshConfig when saveAppConfig commits newer config', async () => {
      const staleConfig = makeConfig({
        server: { ...makeConfig().server, debounce_seconds: 1 },
      });
      const savedConfig = makeConfig({
        server: { ...makeConfig().server, debounce_seconds: 42 },
      });
      const overview = makeOverview();

      let resolveStaleRefresh!: (resp: Response) => void;
      let refreshSignal: AbortSignal | undefined;
      fetchMock.mockImplementation((input, init) => {
        const url = typeof input === 'string' ? input : input.toString();
        const method = (init?.method ?? 'GET').toUpperCase();
        if (method === 'GET' && url === '/api/config') {
          refreshSignal = init?.signal ?? undefined;
          return new Promise<Response>((resolve) => {
            resolveStaleRefresh = resolve;
          });
        }
        if (method === 'PUT' && url === '/api/config') {
          return Promise.resolve(jsonResponse(savedConfig));
        }
        if (method === 'GET' && url === '/api/overview') {
          return Promise.resolve(jsonResponse(overview));
        }
        return Promise.resolve(jsonResponse({}));
      });

      const { result, unmount } = renderHook(() => useAppConfig());
      const staleRefreshPromise = refreshConfig();

      await act(async () => {
        await saveAppConfig(savedConfig);
      });
      expect(refreshSignal?.aborted).toBe(true);
      expect(result.current?.server.debounce_seconds).toBe(42);

      // Even if the stale GET /api/config resolves late, it must not clobber savedConfig
      await act(async () => {
        resolveStaleRefresh(jsonResponse(staleConfig));
        await staleRefreshPromise;
      });
      expect(result.current?.server.debounce_seconds).toBe(42);
      unmount();
    });

    it('discards saveAppConfig post-save state updates if resetAppDomainsStore runs while PUT is in flight', async () => {
      const savedConfig = makeConfig({
        server: { ...makeConfig().server, debounce_seconds: 99 },
      });

      let resolvePut!: (resp: Response) => void;
      const overviewSpy = vi.fn(() => jsonResponse(makeOverview()));
      fetchMock.mockImplementation((input, init) => {
        const url = typeof input === 'string' ? input : input.toString();
        const method = (init?.method ?? 'GET').toUpperCase();
        if (method === 'PUT' && url === '/api/config') {
          return new Promise<Response>((resolve) => {
            resolvePut = resolve;
          });
        }
        if (method === 'GET' && url === '/api/overview') {
          return Promise.resolve(overviewSpy());
        }
        return Promise.resolve(jsonResponse({}));
      });

      const { result, unmount } = renderHook(() => useAppConfig());
      const savePromise = saveAppConfig(savedConfig);

      act(() => {
        resetAppDomainsStore();
      });

      await act(async () => {
        resolvePut(jsonResponse(savedConfig));
        await savePromise;
      });

      expect(result.current).toBeNull();
      expect(overviewSpy).not.toHaveBeenCalled();
      unmount();
    });

    it('pre-aborted bootstrapAll does not abort an in-flight bootstrap or wedge bootstrapping state', async () => {
      const config = makeConfig({
        server: { ...makeConfig().server, debounce_seconds: 77 },
      });

      let resolveConfig!: (resp: Response) => void;
      let inFlightConfigSignal: AbortSignal | undefined;
      fetchMock.mockImplementation((input, init) => {
        const url = typeof input === 'string' ? input : input.toString();
        if (url === '/api/config') {
          inFlightConfigSignal = init?.signal ?? undefined;
          return new Promise<Response>((resolve) => {
            resolveConfig = resolve;
          });
        }
        if (url === '/api/overview') {
          return Promise.resolve(jsonResponse(makeOverview()));
        }
        if (url === '/api/accounts') {
          return Promise.resolve(jsonResponse([]));
        }
        if (url === '/api/accounts/pools') {
          return Promise.resolve(jsonResponse({ pools: [], health: [], drive_roles: [] }));
        }
        if (url === '/api/drives') {
          return Promise.resolve(jsonResponse([]));
        }
        if (url === '/api/tasks') {
          return Promise.resolve(jsonResponse([]));
        }
        if (url === '/api/approvals') {
          return Promise.resolve(jsonResponse([]));
        }
        if (url === '/api/logs') {
          return Promise.resolve(jsonResponse([]));
        }
        return Promise.resolve(jsonResponse({}));
      });

      const { result: bootstrapState, unmount } = renderHook(() => useBootstrapState());

      let inFlightPromise!: Promise<Awaited<ReturnType<typeof bootstrapAll>>>;
      act(() => {
        inFlightPromise = bootstrapAll();
      });

      expect(bootstrapState.current.loading).toBe(true);
      const callsAfterFirstStart = fetchMock.mock.calls.length;
      expect(callsAfterFirstStart).toBeGreaterThan(0);

      const preAbortedCtrl = new AbortController();
      preAbortedCtrl.abort();
      const preAbortedRes = await bootstrapAll(preAbortedCtrl.signal);

      expect(preAbortedRes).toEqual({
        ok: false,
        error: null,
        unauthorized: false,
        aborted: true,
      });
      expect(fetchMock.mock.calls.length).toBe(callsAfterFirstStart);
      expect(inFlightConfigSignal?.aborted).toBe(false);
      expect(bootstrapState.current.loading).toBe(true);

      let firstRes!: Awaited<ReturnType<typeof bootstrapAll>>;
      await act(async () => {
        resolveConfig(jsonResponse(config));
        firstRes = await inFlightPromise;
      });

      expect(firstRes).toEqual({ ok: true, error: null, unauthorized: false, aborted: false });
      expect(bootstrapState.current.loading).toBe(false);
      expect(bootstrapState.current.config?.server.debounce_seconds).toBe(77);
      unmount();
    });
  });
});
