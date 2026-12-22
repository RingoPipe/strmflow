import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { subscribeUnauthorized } from '../api/client';
import { getOverviewSnapshot } from '../stores/overviewStore';
import { useSseLogs } from '../stores/sseLogStore';
import { clearAllToasts, useToasts } from '../stores/toastStore';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeApproval,
  makeConfig,
  makeDrive,
  makeOverview,
  makePool,
  makeTask,
} from '../test/fixtures';
import { fetchMock } from '../test/setup';
import type { RealtimeLogEvent } from '../types/logs';
import { type BootstrapResult, domainsForCompletedJobs, useAppDomains } from './useAppDomains';

describe('domainsForCompletedJobs', () => {
  it('maps each completed job kind to the expected domains and deduplicates results', () => {
    expect(domainsForCompletedJobs([])).toEqual(['overview']);
    expect(domainsForCompletedJobs(['task_sync'])).toEqual(['overview', 'tasks', 'approvals']);
    expect(domainsForCompletedJobs(['tree_pull'])).toEqual(['overview', 'drives']);
    expect(domainsForCompletedJobs(['drive_dedupe'])).toEqual(['overview', 'drives']);
    expect(domainsForCompletedJobs(['drive_inc'])).toEqual([
      'overview',
      'drives',
      'tasks',
      'approvals',
    ]);
    expect(domainsForCompletedJobs(['sa_provision', 'pool_cleanup', 'account_audit'])).toEqual([
      'overview',
      'accounts',
    ]);
    expect(domainsForCompletedJobs(['unknown_job'])).toEqual([
      'overview',
      'drives',
      'tasks',
      'approvals',
    ]);
    expect(domainsForCompletedJobs(['task_sync', 'tree_pull', 'sa_provision'])).toEqual([
      'overview',
      'tasks',
      'approvals',
      'drives',
      'accounts',
    ]);
  });
});

describe('useAppDomains', () => {
  it('hydrates all domains, overviewStore, and sseLogStore on bootstrapAll', async () => {
    const overview = makeOverview({ total_drives: 2 });
    const config = makeConfig({
      server: { ...makeConfig().server, public_url: 'https://demo.test' },
    });
    const account = makeAccount({ id: 'acc-9' });
    const pool = makePool({ id: 'pool-9' });
    const drive = makeDrive({ drive_id: 'drv-9' });
    const task = makeTask({ id: 'task-9' });
    const approval = makeApproval({ id: 'batch-9' });
    const initLogs: RealtimeLogEvent[] = [
      {
        id: 1,
        timestamp: '2026-01-01T00:00:00Z',
        level: 'INFO',
        scope: 'engine',
        message: 'booted',
      },
    ];

    installFetchRouter({
      'GET /api/overview': () => overview,
      'GET /api/config': () => config,
      'GET /api/accounts': () => [account],
      'GET /api/pools': () => ({
        pools: [pool],
        health: [
          {
            account_id: 'acc-9',
            name: 'Primary OAuth',
            email: 'admin@example.com',
            auth_type: 'oauth',
            enabled: true,
            in_flight: 0,
            total_requests: 5,
            error_429: 0,
            error_403: 0,
            error_5xx: 0,
            consecutive_failures: 0,
            cooldown_remaining_secs: 0,
            status: 'healthy',
          },
        ],
        drive_roles: [
          {
            account_id: 'acc-9',
            drive_id: 'drv-9',
            role: 'organizer',
            can_read: true,
            can_write: true,
            probed_at: '2026-01-01T00:00:00Z',
          },
        ],
      }),
      'GET /api/drives': () => [drive],
      'GET /api/tasks': () => [task],
      'GET /api/approvals': () => [approval],
      'GET /api/logs': () => initLogs,
    });

    const onUnauthorized = vi.fn();
    const unsubscribe = subscribeUnauthorized(onUnauthorized);
    try {
      const { result } = renderHook(() => useAppDomains());

      let bootResult: BootstrapResult | undefined;
      await act(async () => {
        bootResult = await result.current.bootstrapAll();
      });

      expect(bootResult).toEqual({ ok: true, error: null, unauthorized: false, aborted: false });
      expect(result.current.bootstrapping).toBe(false);
      expect(result.current.bootstrapError).toBeNull();
      expect(result.current.config).toEqual(config);
      expect(result.current.accounts).toEqual([account]);
      expect(result.current.pools).toEqual([pool]);
      expect(result.current.accountHealth).toHaveLength(1);
      expect(result.current.accountDriveRoles).toHaveLength(1);
      expect(result.current.drives).toEqual([drive]);
      expect(result.current.tasks).toEqual([task]);
      expect(result.current.approvals).toEqual([approval]);
      expect(getOverviewSnapshot()).toEqual(overview);
      const { result: logsResult } = renderHook(() => useSseLogs());
      expect(logsResult.current).toHaveLength(1);
      expect(logsResult.current[0]).toMatchObject(initLogs[0]);
      expect(logsResult.current[0].formattedTime).toMatch(/^\d{2}:\d{2}:\d{2}$/);
      expect(onUnauthorized).not.toHaveBeenCalled();
    } finally {
      unsubscribe();
    }
  });

  it('handles AbortError, 401 UNAUTHORIZED, and network errors in bootstrapAll', async () => {
    const onUnauthorized = vi.fn();
    const unsubscribe = subscribeUnauthorized(onUnauthorized);
    try {
      const { result } = renderHook(() => useAppDomains());

      // AbortError returns aborted result without setting bootstrapError or calling onUnauthorized
      fetchMock.mockRejectedValue(new DOMException('Aborted', 'AbortError'));
      let bootResult: BootstrapResult | undefined;
      await act(async () => {
        bootResult = await result.current.bootstrapAll();
      });
      expect(bootResult).toEqual({ ok: false, error: null, unauthorized: false, aborted: true });
      expect(result.current.bootstrapError).toBeNull();
      expect(onUnauthorized).not.toHaveBeenCalled();

      // HTTP 401 clears bootstrapError and invokes centralized listener once despite parallel calls
      fetchMock.mockImplementation(async () => jsonResponse({ error: 'expired' }, 401));
      await act(async () => {
        bootResult = await result.current.bootstrapAll();
      });
      expect(bootResult).toEqual({ ok: false, error: null, unauthorized: true, aborted: false });
      expect(result.current.bootstrapError).toBeNull();
      expect(onUnauthorized).toHaveBeenCalledTimes(1);

      // Server error sets bootstrapError message
      fetchMock.mockImplementation(async () => jsonResponse({ error: '后端维护中' }, 503));
      await act(async () => {
        bootResult = await result.current.bootstrapAll();
      });
      expect(bootResult).toEqual({
        ok: false,
        error: '后端维护中',
        unauthorized: false,
        aborted: false,
      });
      expect(result.current.bootstrapError).toBe('后端维护中');
      expect(result.current.bootstrapping).toBe(false);
    } finally {
      unsubscribe();
    }
  });

  it('deduplicates refreshDomains calls and forwards 401 errors while ignoring aborts', async () => {
    const calls = installFetchRouter({
      'GET /api/drives': () => [makeDrive({ drive_id: 'drv-new' })],
      'GET /api/tasks': () => [makeTask({ id: 'task-new' })],
      'GET /api/approvals': () => jsonResponse({ error: 'unauthorized' }, 401),
    });

    const onUnauthorized = vi.fn();
    const unsubscribe = subscribeUnauthorized(onUnauthorized);
    try {
      const { result } = renderHook(() => useAppDomains());

      await act(async () => {
        await result.current.refreshDomains(['drives', 'drives', 'tasks', 'approvals']);
      });

      const urls = calls.map((c) => c.url);
      expect(urls).toEqual(['/api/drives', '/api/tasks', '/api/approvals']);
      expect(result.current.drives.map((d) => d.drive_id)).toEqual(['drv-new']);
      expect(result.current.tasks.map((t) => t.id)).toEqual(['task-new']);
      expect(onUnauthorized).toHaveBeenCalledTimes(1);

      // AbortError in refreshOverview is ignored silently
      fetchMock.mockRejectedValueOnce(new DOMException('Aborted', 'AbortError'));
      await act(async () => {
        await result.current.refreshOverview();
      });
      expect(onUnauthorized).toHaveBeenCalledTimes(1);
    } finally {
      unsubscribe();
    }
  });

  it('surfaces non-abort, non-401 refresh errors via toastStore and throttles repeated refreshOverview failures', async () => {
    installFetchRouter({
      'GET /api/drives': () => jsonResponse({ error: '云盘服务异常' }, 503),
      'GET /api/tasks': () => jsonResponse({ error: 'unauthorized' }, 401),
      'GET /api/overview': () => jsonResponse({ error: '概览超时' }, 504),
    });

    const onUnauthorized = vi.fn();
    const unsubscribe = subscribeUnauthorized(onUnauthorized);
    let now = 100_000;
    const nowSpy = vi.spyOn(Date, 'now').mockImplementation(() => now);
    try {
      const { result } = renderHook(() => useAppDomains());
      const { result: toastsResult } = renderHook(() => useToasts());

      await act(async () => {
        await result.current.refreshDomains(['drives', 'tasks']);
      });

      expect(onUnauthorized).toHaveBeenCalledTimes(1);
      expect(toastsResult.current).toHaveLength(1);
      expect(toastsResult.current[0].type).toBe('error');
      expect(toastsResult.current[0].text).toContain('云盘服务异常');

      act(() => {
        clearAllToasts();
      });

      // First background overview failure emits an error toast
      await act(async () => {
        await result.current.refreshOverview();
      });
      expect(toastsResult.current).toHaveLength(1);
      expect(toastsResult.current[0].text).toContain('概览超时');

      // Repeated failure within 10s cooldown window is suppressed
      now += 4_000;
      await act(async () => {
        await result.current.refreshOverview();
      });
      expect(toastsResult.current).toHaveLength(1);
      expect(toastsResult.current[0].repeatCount).toBe(1);

      // Failure after 10s cooldown window notifies again (deduplicated in place on active error toast)
      now += 7_000;
      await act(async () => {
        await result.current.refreshOverview();
      });
      expect(toastsResult.current).toHaveLength(1);
      expect(toastsResult.current[0].repeatCount).toBe(2);
    } finally {
      nowSpy.mockRestore();
      unsubscribe();
    }
  });

  it('aborts older overlapping domain requests and discards out-of-order late responses via reqSeq', async () => {
    const signals: (AbortSignal | undefined)[] = [];
    const resolvers: ((resp: Response) => void)[] = [];

    fetchMock.mockImplementation((_input, init) => {
      signals.push(init?.signal ?? undefined);
      return new Promise<Response>((resolve) => {
        resolvers.push(resolve);
      });
    });

    const { result } = renderHook(() => useAppDomains());

    let firstPromise!: Promise<void>;
    let secondPromise!: Promise<void>;
    act(() => {
      firstPromise = result.current.refreshDrives();
      secondPromise = result.current.refreshDrives();
    });

    expect(signals).toHaveLength(2);
    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);

    // Resolve newer request first, then stale request out of order
    await act(async () => {
      resolvers[1](jsonResponse([makeDrive({ drive_id: 'drv-newer', drive_name: 'Newer' })]));
      await secondPromise;
    });
    expect(result.current.drives.map((d) => d.drive_id)).toEqual(['drv-newer']);

    await act(async () => {
      resolvers[0](jsonResponse([makeDrive({ drive_id: 'drv-stale', drive_name: 'Stale' })]));
      await firstPromise;
    });
    expect(result.current.drives.map((d) => d.drive_id)).toEqual(['drv-newer']);
  });

  it('hydrates healthy domains when non-critical bootstrap endpoints fail and still fails when config fails', async () => {
    const config = makeConfig();
    const drive = makeDrive({ drive_id: 'drv-healthy' });
    const task = makeTask({ id: 'task-healthy' });

    installFetchRouter({
      'GET /api/overview': () => makeOverview({ total_drives: 3 }),
      'GET /api/config': () => config,
      'GET /api/accounts': () => [makeAccount({ id: 'acc-healthy' })],
      'GET /api/pools': () => ({ pools: [makePool({ id: 'pool-healthy' })], health: [] }),
      'GET /api/drives': () => [drive],
      'GET /api/tasks': () => [task],
      'GET /api/approvals': () => jsonResponse({ error: 'approvals unavailable' }, 503),
      'GET /api/logs': () => jsonResponse({ error: 'logs unavailable' }, 500),
    });

    const { result } = renderHook(() => useAppDomains());
    const { result: toastsResult } = renderHook(() => useToasts());

    let bootResult: BootstrapResult | undefined;
    await act(async () => {
      bootResult = await result.current.bootstrapAll();
    });

    expect(bootResult).toEqual({ ok: true, error: null, unauthorized: false, aborted: false });
    expect(result.current.bootstrapError).toBeNull();
    expect(result.current.config).toEqual(config);
    expect(result.current.drives).toEqual([drive]);
    expect(result.current.tasks).toEqual([task]);
    expect(result.current.accounts).toHaveLength(1);
    expect(result.current.pools).toHaveLength(1);
    expect(toastsResult.current).toHaveLength(1);
    expect(toastsResult.current[0].type).toBe('error');
    expect(toastsResult.current[0].text).toContain('待确认删除');
    expect(toastsResult.current[0].text).toContain('运行日志');

    // Critical config failure still fails bootstrapAll
    installFetchRouter({
      'GET /api/overview': () => makeOverview(),
      'GET /api/config': () => jsonResponse({ error: '配置服务不可用' }, 503),
      'GET /api/accounts': () => [],
      'GET /api/pools': () => ({ pools: [], health: [] }),
      'GET /api/drives': () => [],
      'GET /api/tasks': () => [],
      'GET /api/approvals': () => [],
      'GET /api/logs': () => [],
    });

    await act(async () => {
      bootResult = await result.current.bootstrapAll();
    });

    expect(bootResult).toEqual({
      ok: false,
      error: '配置服务不可用',
      unauthorized: false,
      aborted: false,
    });
    expect(result.current.bootstrapError).toBe('配置服务不可用');
  });

  it('aborts in-flight requests and resets all domain states when resetDomains is called', async () => {
    installFetchRouter({
      'GET /api/overview': () => makeOverview(),
      'GET /api/config': () => makeConfig(),
      'GET /api/accounts': () => [makeAccount()],
      'GET /api/pools': () => ({
        pools: [makePool()],
        health: [
          {
            account_id: 'acc-1',
            name: 'Primary OAuth',
            email: 'admin@example.com',
            auth_type: 'oauth',
            enabled: true,
            in_flight: 0,
            total_requests: 1,
            error_429: 0,
            error_403: 0,
            error_5xx: 0,
            consecutive_failures: 0,
            cooldown_remaining_secs: 0,
            status: 'healthy',
          },
        ],
        drive_roles: [
          {
            account_id: 'acc-1',
            drive_id: 'drv-1',
            role: 'organizer',
            can_read: true,
            can_write: true,
            probed_at: '2026-01-01T00:00:00Z',
          },
        ],
      }),
      'GET /api/drives': () => [makeDrive()],
      'GET /api/tasks': () => [makeTask()],
      'GET /api/approvals': () => [makeApproval()],
      'GET /api/logs': () => [],
    });

    const { result } = renderHook(() => useAppDomains());

    await act(async () => {
      await result.current.bootstrapAll();
    });
    expect(result.current.config).not.toBeNull();
    expect(result.current.accounts).toHaveLength(1);
    expect(result.current.pools).toHaveLength(1);
    expect(result.current.accountHealth).toHaveLength(1);
    expect(result.current.accountDriveRoles).toHaveLength(1);
    expect(result.current.drives).toHaveLength(1);
    expect(result.current.tasks).toHaveLength(1);
    expect(result.current.approvals).toHaveLength(1);

    let capturedSignal: AbortSignal | undefined;
    let resolveInFlight!: (resp: Response) => void;
    fetchMock.mockImplementationOnce((_input, init) => {
      capturedSignal = init?.signal ?? undefined;
      return new Promise<Response>((resolve) => {
        resolveInFlight = resolve;
      });
    });

    let pendingRefresh!: Promise<void>;
    act(() => {
      pendingRefresh = result.current.refreshDrives();
    });
    expect(capturedSignal?.aborted).toBe(false);

    act(() => {
      result.current.resetDomains();
    });

    expect(capturedSignal?.aborted).toBe(true);
    expect(result.current.config).toBeNull();
    expect(result.current.accounts).toEqual([]);
    expect(result.current.pools).toEqual([]);
    expect(result.current.accountHealth).toEqual([]);
    expect(result.current.accountDriveRoles).toEqual([]);
    expect(result.current.drives).toEqual([]);
    expect(result.current.tasks).toEqual([]);
    expect(result.current.approvals).toEqual([]);
    expect(result.current.bootstrapError).toBeNull();
    expect(result.current.bootstrapping).toBe(false);

    // Late resolution after resetDomains does not repopulate drives
    await act(async () => {
      resolveInFlight(jsonResponse([makeDrive({ drive_id: 'drv-late' })]));
      await pendingRefresh;
    });
    expect(result.current.drives).toEqual([]);
  });
});
