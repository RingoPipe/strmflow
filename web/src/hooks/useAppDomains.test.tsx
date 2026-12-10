import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { subscribeUnauthorized } from '../api/client';
import { getOverviewSnapshot } from '../stores/overviewStore';
import { useSseLogs } from '../stores/sseLogStore';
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
import type { RealtimeLogEvent } from '../types';
import { domainsForCompletedJobs, useAppDomains } from './useAppDomains';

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

      let ok = false;
      await act(async () => {
        ok = await result.current.bootstrapAll();
      });

      expect(ok).toBe(true);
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

      // AbortError returns false without setting bootstrapError or calling onUnauthorized
      fetchMock.mockRejectedValue(new DOMException('Aborted', 'AbortError'));
      let ok = true;
      await act(async () => {
        ok = await result.current.bootstrapAll();
      });
      expect(ok).toBe(false);
      expect(result.current.bootstrapError).toBeNull();
      expect(onUnauthorized).not.toHaveBeenCalled();

      // HTTP 401 clears bootstrapError and invokes centralized listener once despite parallel calls
      fetchMock.mockImplementation(async () => jsonResponse({ error: 'expired' }, 401));
      await act(async () => {
        ok = await result.current.bootstrapAll();
      });
      expect(ok).toBe(false);
      expect(result.current.bootstrapError).toBeNull();
      expect(onUnauthorized).toHaveBeenCalledTimes(1);

      // Server error sets bootstrapError message
      fetchMock.mockImplementation(async () => jsonResponse({ error: '后端维护中' }, 503));
      await act(async () => {
        ok = await result.current.bootstrapAll();
      });
      expect(ok).toBe(false);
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
});
