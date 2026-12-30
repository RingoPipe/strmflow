import { useState } from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeAll, describe, expect, it } from 'vitest';
import { App } from './App';
import { authApi } from './api/auth';
import { ConfirmProvider } from './components/ui/ConfirmDialog';
import { useConfirm } from './components/ui/confirmContext';
import { triggerJobPoll } from './stores/appDomainsStore';
import { getPageSubTitle, setPageSubTitle } from './stores/pageTitleStore';
import { useSseLogs } from './stores/sseLogStore';
import { notify, useToasts } from './stores/toastStore';
import type { ActiveJob } from './types/common';
import type { DashboardMediaResp } from './types/dashboard';
import { MockEventSource } from './test/setup';
import {
  installFetchRouter,
  type MockRouteHandler,
  jsonResponse,
  makeAccount,
  makeApproval,
  makeConfig,
  makeDrive,
  makeMedium,
  makeOverview,
  makeTask,
  makeWorkflow,
} from './test/fixtures';

function buildBootstrapRoutes(overrides: Record<string, MockRouteHandler> = {}) {
  return {
    'GET /api/overview': () => makeOverview(),
    'GET /api/config': () =>
      makeConfig({ auth: { enabled: true, username: 'admin', password: '', api_token: '' } }),
    'GET /api/accounts': () => [makeAccount()],
    'GET /api/pools': () => ({ pools: [], health: [], drive_roles: [] }),
    'GET /api/drives': () => [makeDrive()],
    'GET /api/tasks': () => [makeTask()],
    'GET /api/approvals': () => [],
    'GET /api/logs': () => [],
    'GET /api/jobs/active': () => [],
    'GET /api/dashboard/media': () => ({
      emby_summaries: [],
      recent_added: [],
      recent_deleted: [],
      generated_at: '2026-01-01T00:00:00Z',
    }),
    'GET /api/dashboard/layout': () => ({ layout: null }),
    ...overrides,
  };
}

describe('App auth gate, SSE connection, logout, and circuit-breaker approvals', () => {
  beforeAll(async () => {
    await Promise.all([import('./components/DashboardPanel'), import('./components/workflows')]);
  }, 30_000);

  it('shows login gate on HTTP 401, surfaces login errors, connects SSE on login, and logs out via API', async () => {
    const user = userEvent.setup();
    let authed = false;
    localStorage.setItem('strmflow_token', 'stale-legacy-token');

    const calls = installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/overview': () =>
          authed ? makeOverview() : jsonResponse({ error: 'unauthorized' }, 401),
        'POST /api/auth/login': (req: { body: { username: string; password: string } }) => {
          if (req.body.password !== 'correct-pass') {
            return jsonResponse({ error: '用户名或密码错误' }, 400);
          }
          authed = true;
          return { ok: true, username: req.body.username };
        },
        'POST /api/auth/logout': () => {
          authed = false;
          return { ok: true };
        },
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    // 401 during bootstrap triggers the login screen with main landmark and h1 heading
    const loginHeading = await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' });
    expect(loginHeading).toBeInTheDocument();
    const loginMain = screen.getByRole('main');
    expect(loginMain).toContainElement(loginHeading);

    // Before login error, credential inputs are valid and do not reference a missing error ID
    const userInput = screen.getByLabelText('用户名');
    const passInput = screen.getByLabelText('密码');
    expect(userInput).toHaveAttribute('aria-invalid', 'false');
    expect(passInput).toHaveAttribute('aria-invalid', 'false');
    expect(userInput).not.toHaveAttribute('aria-describedby');
    expect(passInput).not.toHaveAttribute('aria-describedby');

    // Failed login shows alert banner, binds inputs via aria-invalid/aria-describedby, and purges legacy token
    await user.type(passInput, 'wrong-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));
    const errAlert = await screen.findByRole('alert');
    expect(errAlert).toHaveTextContent('用户名或密码错误');
    expect(errAlert.id).toBeTruthy();
    expect(userInput).toHaveAttribute('aria-invalid', 'true');
    expect(passInput).toHaveAttribute('aria-invalid', 'true');
    expect(userInput).toHaveAttribute('aria-describedby', errAlert.id);
    expect(passInput).toHaveAttribute('aria-describedby', errAlert.id);
    expect(localStorage.getItem('strmflow_token')).toBeNull();

    // Successful login leaves auth gate and opens cookie-authenticated SSE to /api/events
    await user.clear(passInput);
    await user.type(passInput, 'correct-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    await waitFor(() => {
      expect(screen.queryByText('StrmFlow 登录')).not.toBeInTheDocument();
    });

    const loginCalls = calls.filter((c) => c.method === 'POST' && c.url === '/api/auth/login');
    expect(loginCalls[1].body).toEqual({ username: 'admin', password: 'correct-pass' });

    await waitFor(() => {
      const activeEs = MockEventSource.instances.find((es) => !es.closed);
      expect(activeEs).toBeDefined();
      expect(activeEs?.url).toBe('/api/events');
    });

    // Logout calls /api/auth/logout, closes SSE, and returns to login screen
    const logoutBtn = await screen.findByRole('button', { name: /退出/ });
    await user.click(logoutBtn);

    expect(await screen.findByText('StrmFlow 登录')).toBeInTheDocument();
    expect(calls.some((c) => c.method === 'POST' && c.url === '/api/auth/logout')).toBe(true);
    const lastEs = MockEventSource.instances[MockEventSource.instances.length - 1];
    expect(lastEs.closed).toBe(true);
  });

  it('exposes ViewSkeleton as a busy status live region during initial bootstrap loading', async () => {
    let resolveConfig!: (value: ReturnType<typeof makeConfig>) => void;
    const pendingConfig = new Promise<ReturnType<typeof makeConfig>>((resolve) => {
      resolveConfig = resolve;
    });

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () => pendingConfig,
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    const loadingStatus = await screen.findByRole('status', { name: '加载中' });
    expect(loadingStatus).toHaveAttribute('aria-busy', 'true');
    expect(loadingStatus).toHaveAttribute('aria-label', '加载中');

    resolveConfig(
      makeConfig({ auth: { enabled: false, username: 'admin', password: '', api_token: '' } })
    );
    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
  });

  it('opens circuit-breaker modal and supports approving and rejecting pending deletion batches', async () => {
    const user = userEvent.setup();

    let batches = [
      makeApproval({ id: 'batch-1', task_name: 'Movies Sync', reason: '净删除超限 A' }),
      makeApproval({ id: 'batch-2', task_name: 'TV Sync', reason: '净删除超限 B' }),
    ];

    const calls = installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/approvals': () => batches,
        'POST /api/approvals/batch-1/approve': () => {
          batches = batches.filter((b) => b.id !== 'batch-1');
          return { strm_deleted: 12 };
        },
        'DELETE /api/approvals/batch-2': () => {
          batches = batches.filter((b) => b.id !== 'batch-2');
          return { ok: true };
        },
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    // Pending approval badge appears in header
    const badgeBtn = await screen.findByRole('button', { name: /待办审批/ });
    expect(badgeBtn).toHaveTextContent('2');
    await user.click(badgeBtn);

    expect(await screen.findByText('防炸库熔断 · 待确认删除 (2)')).toBeInTheDocument();
    expect(screen.getByText('净删除超限 A')).toBeInTheDocument();
    expect(screen.getByText('净删除超限 B')).toBeInTheDocument();

    // Approve first batch
    const approveButtons = screen.getAllByRole('button', { name: '放行执行' });
    await user.click(approveButtons[0]);

    await waitFor(() => {
      expect(
        calls.some((c) => c.method === 'POST' && c.url === '/api/approvals/batch-1/approve')
      ).toBe(true);
    });
    await waitFor(() => {
      expect(screen.queryByText('净删除超限 A')).not.toBeInTheDocument();
    });

    // Reject remaining batch
    await user.click(screen.getByRole('button', { name: '忽略' }));
    await waitFor(() => {
      expect(calls.some((c) => c.method === 'DELETE' && c.url === '/api/approvals/batch-2')).toBe(
        true
      );
    });
    expect(await screen.findByText('暂无待处理的审批批次')).toBeInTheDocument();
  });

  it('closes SSE, resets stores, shows LoginGate on mid-session 401, and restores workspace after re-login', async () => {
    const user = userEvent.setup();
    let sessionValid = true;
    const runningJob: ActiveJob = {
      id: 'job-mid-401',
      kind: 'sync',
      target_id: 'task-1',
      target_name: 'Nightly Sync',
      action_label: '增量同步',
      phase: '扫描中',
      processed: 5,
      total: 20,
      state: 'running',
      can_pause: true,
      can_cancel: true,
      started_at: '2026-01-01T00:00:00Z',
      elapsed_seconds: 3,
    };

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/overview': () =>
          sessionValid
            ? makeOverview({ total_tasks: 7 })
            : jsonResponse({ error: 'unauthorized' }, 401),
        'GET /api/jobs/active': () =>
          sessionValid ? [runningJob] : jsonResponse({ error: 'unauthorized' }, 401),
        'POST /api/auth/login': () => {
          sessionValid = true;
          return { ok: true, username: 'admin' };
        },
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    // Wait for initial authenticated shell, active job banner, and SSE stream
    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    expect(await screen.findByRole('region', { name: '后台运行任务' })).toBeInTheDocument();
    await waitFor(() => {
      expect(MockEventSource.instances.some((es) => !es.closed)).toBe(true);
    });
    const firstEs = MockEventSource.instances[MockEventSource.instances.length - 1];

    // Expire session mid-session and trigger a tab switch (which triggers active job poll)
    sessionValid = false;
    const nav = screen.getByRole('navigation', { name: '主导航' });
    const tasksNavBtn = within(nav).getByRole('button', { name: /同步任务/ });
    await user.click(tasksNavBtn);

    // Mid-session 401 closes SSE, clears active jobs, and shows LoginGate
    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();
    expect(firstEs.closed).toBe(true);
    expect(screen.queryByRole('region', { name: '后台运行任务' })).not.toBeInTheDocument();

    // Re-login restores workspace and opens a fresh SSE connection
    await user.type(screen.getByLabelText('密码'), 'restored-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    await waitFor(() => {
      expect(screen.queryByText('StrmFlow 登录')).not.toBeInTheDocument();
    });
    expect(await screen.findByRole('region', { name: '后台运行任务' })).toBeInTheDocument();
    await waitFor(() => {
      const latestEs = MockEventSource.instances[MockEventSource.instances.length - 1];
      expect(latestEs).not.toBe(firstEs);
      expect(latestEs.closed).toBe(false);
    });
  });

  it('keeps triggerJobPoll working across logout reset and re-login while AppShell stays mounted', async () => {
    window.history.replaceState({}, '', '/');
    const user = userEvent.setup();
    let authed = true;
    let activeJobPollCount = 0;

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/overview': () =>
          authed ? makeOverview() : jsonResponse({ error: 'unauthorized' }, 401),
        'GET /api/jobs/active': () => {
          if (!authed) {
            return jsonResponse({ error: 'unauthorized' }, 401);
          }
          activeJobPollCount += 1;
          return [];
        },
        'POST /api/auth/logout': () => {
          authed = false;
          return { ok: true };
        },
        'POST /api/auth/login': () => {
          authed = true;
          return { ok: true, username: 'admin' };
        },
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    await waitFor(() => {
      expect(activeJobPollCount).toBeGreaterThanOrEqual(1);
    });

    const logoutBtn = await screen.findByRole('button', { name: /退出/ });
    await user.click(logoutBtn);
    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();

    const pollsWhileLoggedOut = activeJobPollCount;
    act(() => {
      triggerJobPoll();
    });
    expect(activeJobPollCount).toBe(pollsWhileLoggedOut);

    await user.type(screen.getByLabelText('密码'), 'restored-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));
    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();

    await waitFor(() => {
      expect(activeJobPollCount).toBeGreaterThan(pollsWhileLoggedOut);
    });

    const pollsAfterRelogin = activeJobPollCount;
    act(() => {
      triggerJobPoll();
    });
    await waitFor(() => {
      expect(activeJobPollCount).toBeGreaterThan(pollsAfterRelogin);
    });
  });

  it('surfaces HTTP 403 CSRF validation failed without crashing shell and allows subsequent mutation to succeed', async () => {
    const user = userEvent.setup();
    let rejectWithCsrf = true;
    let batches = [makeApproval({ id: 'batch-csrf', task_name: 'CSRF Batch', reason: '超限保护' })];

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/approvals': () => batches,
        'POST /api/approvals/batch-csrf/approve': () => {
          if (rejectWithCsrf) {
            return jsonResponse({ error: 'CSRF validation failed' }, 403);
          }
          batches = [];
          return { strm_deleted: 4 };
        },
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    const badgeBtn = await screen.findByRole('button', { name: /待办审批/ });
    await user.click(badgeBtn);
    expect(await screen.findByText('超限保护')).toBeInTheDocument();

    // First attempt hits HTTP 403 CSRF validation failed
    await user.click(screen.getByRole('button', { name: '放行执行' }));
    const alertRegion = screen.getByTestId('toast-alert-region');
    await waitFor(() => {
      expect(alertRegion).toHaveTextContent('CSRF validation failed');
    });

    // Shell remains intact (not redirected to LoginGate) and navigation stays mounted behind the dialog
    expect(screen.queryByText('StrmFlow 登录')).not.toBeInTheDocument();
    expect(screen.getByRole('navigation', { hidden: true })).toHaveAttribute(
      'aria-label',
      '主导航'
    );

    // Subsequent valid request succeeds cleanly
    rejectWithCsrf = false;
    await user.click(screen.getByRole('button', { name: '放行执行' }));
    expect(await screen.findByText('暂无待处理的审批批次')).toBeInTheDocument();
  });

  it('transitions to LoginGate and closes SSE when a panel saveConfig request returns HTTP 401', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () =>
          makeConfig({
            auth: { enabled: true, username: 'admin', password: '', api_token: '' },
            rclone_targets: [
              {
                id: 'rc-1',
                name: 'Primary Rclone',
                enabled: true,
                host: 'http://127.0.0.1:5572',
                endpoint: '/vfs/refresh',
                username: 'admin',
                password: '',
                timeout_seconds: 60,
                wait_sync: true,
                mappings: [],
                regex_mappings: [],
              },
            ],
          }),
        'PUT /api/config': () => jsonResponse({ error: 'session expired' }, 401),
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    await screen.findByRole('heading', { level: 1, name: '仪表盘' });

    await waitFor(() => {
      const activeEs = MockEventSource.instances.find((es) => !es.closed);
      expect(activeEs).toBeDefined();
    });

    await user.click(screen.getByRole('button', { name: /挂载与缓存/ }));
    const toggle = await screen.findByRole('switch', { name: '启用 Rclone Primary Rclone' });
    await user.click(toggle);

    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();
    const lastEs = MockEventSource.instances[MockEventSource.instances.length - 1];
    expect(lastEs.closed).toBe(true);
  });

  it('clears domain state, SSE logs, and toasts on logout and keeps LoginGate submitting until re-login bootstrap completes', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');
    let sessionIndex = 1;
    let resolveReloginConfig: ((value: ReturnType<typeof makeConfig>) => void) | null = null;

    function LogProbe() {
      const logs = useSseLogs();
      const toasts = useToasts();
      return (
        <div>
          <span data-testid="sse-log-count">{logs.length}</span>
          <span data-testid="toast-count">{toasts.length}</span>
        </div>
      );
    }

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () => {
          if (sessionIndex === 2) {
            return new Promise<ReturnType<typeof makeConfig>>((resolve) => {
              resolveReloginConfig = resolve;
            });
          }
          return makeConfig({
            auth: { enabled: true, username: 'admin', password: '', api_token: '' },
          });
        },
        'GET /api/drives': () =>
          sessionIndex === 1
            ? [makeDrive({ drive_id: 'drv-session-1', drive_name: 'Old Session Drive' })]
            : [makeDrive({ drive_id: 'drv-session-2', drive_name: 'New Session Drive' })],
        'GET /api/approvals': () =>
          sessionIndex === 1 ? [makeApproval({ id: 'batch-old', task_name: 'Old Approval' })] : [],
        'GET /api/logs': () =>
          sessionIndex === 1
            ? [
                {
                  id: 10,
                  timestamp: '2026-01-01T00:00:00Z',
                  level: 'INFO',
                  scope: 'engine',
                  message: 'session-1-log',
                },
              ]
            : [],
        'POST /api/auth/logout': () => ({ ok: true }),
        'POST /api/auth/login': () => {
          sessionIndex = 2;
          return { ok: true, username: 'admin' };
        },
      })
    );

    render(
      <ConfirmProvider>
        <LogProbe />
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: /待办审批/ })).toHaveTextContent('1');
    expect(screen.getByTestId('sse-log-count')).toHaveTextContent('1');

    act(() => {
      notify('info', 'stale-session-toast');
    });
    await waitFor(() => {
      expect(screen.getByTestId('toast-count')).toHaveTextContent('1');
    });

    await user.click(screen.getByRole('button', { name: /退出/ }));
    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();
    expect(screen.getByTestId('sse-log-count')).toHaveTextContent('0');
    expect(screen.getByTestId('toast-count')).toHaveTextContent('0');

    // Submit re-login while bootstrap is still pending
    await user.type(screen.getByLabelText('密码'), 'next-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    await waitFor(() => {
      expect(resolveReloginConfig).not.toBeNull();
    });
    expect(screen.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '登录中...' })).toBeDisabled();
    expect(screen.queryByRole('button', { name: /待办审批/ })).not.toBeInTheDocument();

    resolveReloginConfig!(
      makeConfig({ auth: { enabled: true, username: 'admin', password: '', api_token: '' } })
    );

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /待办审批/ })).not.toBeInTheDocument();
    expect(screen.getByTestId('sse-log-count')).toHaveTextContent('0');
  });

  it('clears domain state, SSE logs, and toasts on mid-session 401 and prevents stale data flash on re-login', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');
    let sessionValid = true;
    let reloginStarted = false;
    let resolveReloginConfig: ((value: ReturnType<typeof makeConfig>) => void) | null = null;

    function LogProbe() {
      const logs = useSseLogs();
      const toasts = useToasts();
      return (
        <div>
          <span data-testid="sse-log-count">{logs.length}</span>
          <span data-testid="toast-count">{toasts.length}</span>
        </div>
      );
    }

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () => {
          if (reloginStarted) {
            return new Promise<ReturnType<typeof makeConfig>>((resolve) => {
              resolveReloginConfig = resolve;
            });
          }
          return makeConfig({
            auth: { enabled: true, username: 'admin', password: '', api_token: '' },
          });
        },
        'GET /api/approvals': () =>
          reloginStarted ? [] : [makeApproval({ id: 'batch-401', task_name: 'Before 401' })],
        'GET /api/logs': () =>
          reloginStarted
            ? []
            : [
                {
                  id: 22,
                  timestamp: '2026-01-01T00:00:00Z',
                  level: 'INFO',
                  scope: 'engine',
                  message: 'before-401-log',
                },
              ],
        'GET /api/jobs/active': () =>
          sessionValid ? [] : jsonResponse({ error: 'unauthorized' }, 401),
        'POST /api/auth/login': () => {
          sessionValid = true;
          reloginStarted = true;
          return { ok: true, username: 'admin' };
        },
      })
    );

    render(
      <ConfirmProvider>
        <LogProbe />
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    expect(await screen.findByRole('button', { name: /待办审批/ })).toHaveTextContent('1');
    expect(screen.getByTestId('sse-log-count')).toHaveTextContent('1');

    act(() => {
      notify('error', 'pre-401-toast');
    });
    await waitFor(() => {
      expect(screen.getByTestId('toast-count')).toHaveTextContent('1');
    });

    sessionValid = false;
    const nav = screen.getByRole('navigation', { name: '主导航' });
    await user.click(within(nav).getByRole('button', { name: /同步任务/ }));

    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();
    expect(screen.getByTestId('sse-log-count')).toHaveTextContent('0');
    expect(screen.getByTestId('toast-count')).toHaveTextContent('0');

    await user.type(screen.getByLabelText('密码'), 'relogin-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    await waitFor(() => {
      expect(resolveReloginConfig).not.toBeNull();
    });
    expect(screen.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '登录中...' })).toBeDisabled();

    resolveReloginConfig!(
      makeConfig({ auth: { enabled: true, username: 'admin', password: '', api_token: '' } })
    );

    expect(await screen.findByRole('heading', { level: 1, name: '同步任务' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /待办审批/ })).not.toBeInTheDocument();
    expect(screen.getByTestId('sse-log-count')).toHaveTextContent('0');
  });

  it('surfaces bootstrap error alert on LoginGate when post-login GET /api/config fails with 503 and recovers on retry', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');
    let phase: 'unauthenticated' | 'config-503' | 'ready' = 'unauthenticated';

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () => {
          if (phase === 'unauthenticated') {
            return jsonResponse({ error: 'unauthorized' }, 401);
          }
          if (phase === 'config-503') {
            return jsonResponse({ error: '配置服务暂时不可用' }, 503);
          }
          return makeConfig({
            auth: { enabled: true, username: 'admin', password: '', api_token: '' },
          });
        },
        'POST /api/auth/login': () => {
          if (phase === 'unauthenticated') {
            phase = 'config-503';
          }
          return { ok: true, username: 'admin' };
        },
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();

    await user.type(screen.getByLabelText('密码'), 'valid-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('配置服务暂时不可用');
    expect(screen.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '登录' })).toBeEnabled();

    phase = 'ready';
    await user.type(screen.getByLabelText('密码'), 'valid-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    expect(
      screen.queryByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).not.toBeInTheDocument();
  });

  it('surfaces actionable session-cookie alert on LoginGate when post-login GET /api/config still returns 401', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () => jsonResponse({ error: 'unauthorized' }, 401),
        'POST /api/auth/login': () => ({ ok: true, username: 'admin' }),
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();

    await user.type(screen.getByLabelText('密码'), 'valid-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('登录会话未生效');
    expect(screen.getByRole('heading', { level: 1, name: 'StrmFlow 登录' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '登录' })).toBeEnabled();
  });

  it('dismisses open ConfirmDialog, clears cachedDashboardMedia, and resets pageTitleStore on HTTP 401', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');
    let sessionIndex = 1;
    let sessionValid = true;
    let resolveSession2Media: ((value: DashboardMediaResp) => void) | null = null;

    const session1Media: DashboardMediaResp = {
      emby_connected: true,
      emby_summaries: [
        {
          server_id: 'emby-1',
          server_name: 'Session1 Emby Server',
          public_host: 'http://emby.local:8096',
          emby_server_uid: 'uid-1',
          movie_count: 120,
          series_count: 14,
          episode_count: 340,
          libraries: [],
        },
      ],
      latest_items: [
        {
          server_id: 'emby-1',
          server_name: 'Session1 Emby Server',
          emby_server_uid: 'uid-1',
          item_id: 'item-1',
          name: 'Prior Session Film',
          item_type: 'Movie',
          year: 2025,
          library_id: 'lib-1',
          library_name: 'Movies',
          date_created: '2026-01-01T00:00:00Z',
          has_primary_image: false,
        },
      ],
      recent_added: [],
      recent_deleted: [],
      today_added_count: 1,
      today_deleted_count: 0,
    };

    function ConfirmProbe() {
      const confirm = useConfirm();
      const [status, setStatus] = useState('idle');
      return (
        <div>
          <button
            type="button"
            onClick={() => {
              void confirm({
                title: '敏感删除确认',
                message: '确认永久删除该媒体库？',
              }).then((ok) => setStatus(ok ? 'confirmed' : 'cancelled'));
            }}
          >
            打开危险确认框
          </button>
          <span data-testid="confirm-probe-status">{status}</span>
        </div>
      );
    }

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/overview': () =>
          sessionValid ? makeOverview() : jsonResponse({ error: 'unauthorized' }, 401),
        'GET /api/dashboard/media': () => {
          if (sessionIndex === 1) return session1Media;
          return new Promise<DashboardMediaResp>((resolve) => {
            resolveSession2Media = resolve;
          });
        },
        'POST /api/auth/login': () => {
          sessionIndex = 2;
          sessionValid = true;
          return { ok: true, username: 'admin' };
        },
      })
    );

    render(
      <ConfirmProvider>
        <ConfirmProbe />
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByText('Prior Session Film')).toBeInTheDocument();

    act(() => {
      setPageSubTitle('敏感详情页');
    });
    expect(getPageSubTitle()).toBe('敏感详情页');

    await user.click(screen.getByRole('button', { name: '打开危险确认框' }));
    expect(await screen.findByRole('heading', { name: '敏感删除确认' })).toBeInTheDocument();

    // Trigger HTTP 401 while the confirmation dialog is open
    sessionValid = false;
    await act(async () => {
      await authApi.getOverview().catch(() => {});
    });

    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: '敏感删除确认' })).not.toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByTestId('confirm-probe-status')).toHaveTextContent('cancelled');
    });
    expect(getPageSubTitle()).toBeNull();

    // Re-login with pending media fetch must not flash prior session's cached Emby media
    await user.type(screen.getByLabelText('密码'), 'next-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    await waitFor(() => {
      expect(resolveSession2Media).not.toBeNull();
    });
    expect(screen.queryByText('Prior Session Film')).not.toBeInTheDocument();

    resolveSession2Media!({
      emby_connected: false,
      emby_summaries: [],
      latest_items: [],
      recent_added: [],
      recent_deleted: [],
      today_added_count: 0,
      today_deleted_count: 0,
    });
  });

  it('guards logout with confirmLeave when dirty, blocks duplicate clicks, closes SSE immediately, and awaits server logout before mounting LoginGate', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');
    const wf = makeWorkflow({ id: 'wf-logout', name: 'Logout Guard Flow' });
    let resolveLogout: ((value: { ok: boolean }) => void) | null = null;

    const calls = installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/workflows': () => [wf],
        'GET /api/workflows/wf-logout/runs': () => [],
        'POST /api/auth/logout': () =>
          new Promise<{ ok: boolean }>((resolve) => {
            resolveLogout = resolve;
          }),
        'POST /api/auth/login': () => ({ ok: true, username: 'admin' }),
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    await waitFor(() => {
      expect(MockEventSource.instances.some((es) => !es.closed)).toBe(true);
    });

    // Navigate to Workflows and make the draft dirty
    await user.click(screen.getByRole('button', { name: /工作流编排/ }));
    const nameInput = await screen.findByLabelText('工作流名称', {}, { timeout: 5000 });
    await user.type(nameInput, ' edited');
    expect(screen.getByText('未保存')).toBeInTheDocument();

    // Clicking logout opens unsaved changes confirmation; declining keeps user logged in
    const logoutBtn = screen.getByRole('button', { name: /退出/ });
    await user.click(logoutBtn);
    expect(await screen.findByText('离开工作流编排')).toBeInTheDocument();
    expect(calls.filter((c) => c.method === 'POST' && c.url === '/api/auth/logout')).toHaveLength(
      0
    );

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.getByLabelText('工作流名称')).toBeInTheDocument();
    expect(calls.filter((c) => c.method === 'POST' && c.url === '/api/auth/logout')).toHaveLength(
      0
    );

    // Click logout again, confirm leaving -> closes SSE immediately and awaits POST /api/auth/logout before mounting LoginGate
    await user.click(screen.getByRole('button', { name: /退出/ }));
    const confirmLeaveBtn = await screen.findByRole('button', { name: '放弃修改并离开' });
    const activeEsBeforeLogout = MockEventSource.instances[MockEventSource.instances.length - 1];
    await user.click(confirmLeaveBtn);

    await waitFor(() => {
      expect(resolveLogout).not.toBeNull();
    });
    expect(activeEsBeforeLogout.closed).toBe(true);
    expect(
      screen.queryByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).not.toBeInTheDocument();
    expect(calls.filter((c) => c.method === 'POST' && c.url === '/api/auth/logout')).toHaveLength(
      1
    );

    // Duplicate logout click while server logout is in flight is ignored
    fireEvent.click(screen.getByRole('button', { name: /退出/ }));
    expect(calls.filter((c) => c.method === 'POST' && c.url === '/api/auth/logout')).toHaveLength(
      1
    );

    // Complete server cookie invalidation -> resets session state and mounts LoginGate
    await act(async () => {
      resolveLogout!({ ok: true });
      await Promise.resolve();
    });

    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();
    expect(screen.queryByLabelText('工作流名称')).not.toBeInTheDocument();
  });

  it('blocks rapid duplicate logout clicks after login and awaits server logout before mounting LoginGate', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');
    let authed = false;
    let resolveLogout: ((value: { ok: boolean }) => void) | null = null;

    const calls = installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/overview': () =>
          authed ? makeOverview() : jsonResponse({ error: 'unauthorized' }, 401),
        'POST /api/auth/login': () => {
          authed = true;
          return { ok: true, username: 'admin' };
        },
        'POST /api/auth/logout': () =>
          new Promise<{ ok: boolean }>((resolve) => {
            resolveLogout = resolve;
          }),
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('密码'), { target: { value: 'pass' } });
    await user.click(screen.getByRole('button', { name: '登录' }));
    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();

    const freshLogoutBtn = screen.getByRole('button', { name: /退出/ });
    fireEvent.click(freshLogoutBtn);
    fireEvent.click(freshLogoutBtn);

    await waitFor(() => {
      expect(resolveLogout).not.toBeNull();
    });
    expect(
      screen.queryByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).not.toBeInTheDocument();
    expect(calls.filter((c) => c.method === 'POST' && c.url === '/api/auth/logout')).toHaveLength(
      1
    );

    await act(async () => {
      resolveLogout!({ ok: true });
      await Promise.resolve();
    });
    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();
  });

  it('never opens SSE on unauthenticated initial load', async () => {
    window.history.replaceState({}, '', '/');

    let resolveAuthCheck!: (value: Response) => void;
    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () =>
          new Promise<Response>((resolve) => {
            resolveAuthCheck = resolve;
          }),
        'GET /api/overview': () => jsonResponse({ error: 'unauthorized' }, 401),
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();
    expect(MockEventSource.instances).toHaveLength(0);

    await act(async () => {
      resolveAuthCheck(jsonResponse({ error: 'unauthorized' }, 401));
      await Promise.resolve();
    });
    expect(MockEventSource.instances).toHaveLength(0);
  });

  it('connects SSE with seeded initial logs in no-auth mode after config loads', async () => {
    window.history.replaceState({}, '', '/');
    let resolveNoAuthConfig!: (value: ReturnType<typeof makeConfig>) => void;
    function SseLogProbe() {
      const logs = useSseLogs();
      return <span data-testid="noauth-sse-log-count">{logs.length}</span>;
    }

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () =>
          new Promise<ReturnType<typeof makeConfig>>((resolve) => {
            resolveNoAuthConfig = resolve;
          }),
        'GET /api/logs': () => [
          {
            id: 1,
            timestamp: '2026-01-01T00:00:00Z',
            level: 'INFO',
            scope: 'engine',
            message: 'noauth-initial-log',
          },
        ],
      })
    );

    render(
      <ConfirmProvider>
        <SseLogProbe />
        <App />
      </ConfirmProvider>
    );

    await waitFor(() => {
      expect(resolveNoAuthConfig).toBeDefined();
    });
    expect(MockEventSource.instances).toHaveLength(0);

    resolveNoAuthConfig(
      makeConfig({ auth: { enabled: false, username: 'admin', password: '', api_token: '' } })
    );

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();
    expect(screen.getByTestId('noauth-sse-log-count')).toHaveTextContent('1');
    await waitFor(() => {
      const activeEs = MockEventSource.instances.find((es) => !es.closed);
      expect(activeEs).toBeDefined();
      expect(activeEs?.url).toBe('/api/events');
    });
  });

  it('clears pendingServerBuild banner on logout even when server logout rejects', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');
    const wf = makeWorkflow({ id: 'wf-build-banner', name: 'Build Banner Flow' });
    let buildHeader = 'build-logout-v1';

    const withBuildHeader = (body: unknown) =>
      new Response(JSON.stringify(body), {
        status: 200,
        headers: {
          'Content-Type': 'application/json',
          'x-strmflow-build': buildHeader,
        },
      });

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/overview': () => withBuildHeader(makeOverview()),
        'GET /api/workflows': () => withBuildHeader([wf]),
        'GET /api/workflows/wf-build-banner/runs': () => withBuildHeader([]),
        'POST /api/auth/logout': () => jsonResponse({ error: 'network glitch' }, 500),
        'POST /api/auth/login': () => ({ ok: true, username: 'admin' }),
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();

    // Make workflow draft dirty so a server build change sets pendingServerBuild instead of reloading
    await user.click(screen.getByRole('button', { name: /工作流编排/ }));
    const nameInput = await screen.findByLabelText('工作流名称', {}, { timeout: 5000 });
    await user.type(nameInput, ' dirty');

    buildHeader = 'build-logout-v2';
    await act(async () => {
      await authApi.getOverview();
    });

    expect(await screen.findByRole('status', { name: '版本更新提示' })).toBeInTheDocument();

    // Logout confirms leaving, server logout fails with 500, yet client still resets and mounts LoginGate
    await user.click(screen.getByRole('button', { name: /退出/ }));
    await user.click(await screen.findByRole('button', { name: '放弃修改并离开' }));

    expect(
      await screen.findByRole('heading', { level: 1, name: 'StrmFlow 登录' })
    ).toBeInTheDocument();

    // Re-login must not display the stale version update banner from the previous session
    await user.type(screen.getByLabelText('密码'), 'pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    expect(
      await screen.findByRole('heading', { level: 1, name: '工作流编排' })
    ).toBeInTheDocument();
    expect(screen.queryByRole('status', { name: '版本更新提示' })).not.toBeInTheDocument();
  });
});

describe('App shell ARIA landmarks, skip link, headings, and persistent live regions', () => {
  beforeAll(async () => {
    await Promise.all([import('./components/DashboardPanel'), import('./components/workflows')]);
  }, 30_000);

  it('focuses the skip link on first Tab, moves focus to main, and updates landmarks/headings/document.title on navigation', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');

    installFetchRouter(buildBootstrapRoutes());

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    // Wait for dashboard to load
    const h1 = await screen.findByRole('heading', { level: 1, name: '仪表盘' });
    expect(h1).toBeInTheDocument();
    expect(document.title).toBe('仪表盘 · StrmFlow');

    // Main content owns the sole h1 and banner holds the decorative breadcrumb divider
    expect(h1.closest('main')).not.toBeNull();
    const header = screen.getByRole('banner');
    const divider = within(header).getByText('/');
    expect(divider).toHaveAttribute('aria-hidden', 'true');

    // Pre-mounted live regions exist even before any toast or job appears
    expect(screen.getByTestId('toast-alert-region')).toHaveAttribute('role', 'alert');
    expect(screen.getByTestId('toast-status-region')).toHaveAttribute('role', 'status');
    expect(screen.getByTestId('job-status-announcer')).toHaveAttribute('role', 'status');

    // First Tab stop is the focus-visible skip link targeting #main-content
    await user.tab();
    const skipLink = screen.getByRole('link', { name: '跳至主内容' });
    expect(skipLink).toHaveFocus();
    expect(skipLink).toHaveAttribute('href', '#main-content');
    expect(skipLink.className).toContain('sr-only');
    expect(skipLink.className).toContain('focus:not-sr-only');

    // Activating skip link moves focus to <main id="main-content" tabIndex={-1}>
    const main = screen.getByRole('main');
    expect(main).toHaveAttribute('id', 'main-content');
    expect(main).toHaveAttribute('tabindex', '-1');
    await user.click(skipLink);
    expect(main).toHaveFocus();

    // Navigation landmark is labeled, semantically grouped, and marks active page with aria-current="page"
    const nav = screen.getByRole('navigation', { name: '主导航' });
    expect(within(nav).getAllByRole('group').length).toBeGreaterThanOrEqual(5);
    expect(within(nav).getAllByRole('list').length).toBeGreaterThanOrEqual(5);

    const dashboardNavBtn = within(nav).getByRole('button', { name: '仪表盘' });
    const tasksNavBtn = within(nav).getByRole('button', { name: /同步任务/ });
    expect(dashboardNavBtn).toHaveAttribute('aria-current', 'page');
    expect(tasksNavBtn).not.toHaveAttribute('aria-current');

    // Navigating updates h1, aria-current, and document.title
    await user.click(tasksNavBtn);
    expect(await screen.findByRole('heading', { level: 1, name: '同步任务' })).toBeInTheDocument();
    expect(tasksNavBtn).toHaveAttribute('aria-current', 'page');
    expect(dashboardNavBtn).not.toHaveAttribute('aria-current');
    expect(document.title).toBe('同步任务 · StrmFlow');
  });

  it('announces error and info toasts in pre-mounted alert/status regions and announces active job state transitions without timer noise', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');

    let currentJobs: ActiveJob[] = [
      {
        id: 'job-1',
        kind: 'sync',
        target_id: 'task-1',
        target_name: 'Movies Sync',
        action_label: '增量同步',
        phase: '扫描变更中',
        processed: 10,
        total: 100,
        state: 'running',
        can_pause: true,
        can_cancel: true,
        started_at: '2026-01-01T00:00:00Z',
        elapsed_seconds: 5,
      },
    ];
    let failResume = false;

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/jobs/active': () => currentJobs,
        'POST /api/jobs/job-1/pause': () => {
          currentJobs = [{ ...currentJobs[0], state: 'paused', phase: '已暂停' }];
          return { ok: true };
        },
        'POST /api/jobs/job-1/resume': () => {
          if (failResume) {
            return jsonResponse({ error: '恢复任务失败' }, 500);
          }
          currentJobs = [];
          return { ok: true };
        },
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    // Active jobs bar is exposed as a named region and initial job start is announced
    const jobsRegion = await screen.findByRole('region', { name: '后台运行任务' });
    expect(jobsRegion).toBeInTheDocument();
    expect(within(jobsRegion).getByText('Movies Sync')).toBeInTheDocument();
    expect(jobsRegion).not.toHaveAttribute('aria-live');

    const jobAnnouncer = screen.getByTestId('job-status-announcer');
    await waitFor(() => {
      expect(jobAnnouncer).toHaveTextContent('后台任务「Movies Sync」增量同步已开始');
    });
    // Elapsed timer text is not mixed into the job status announcer
    expect(jobAnnouncer.textContent).not.toMatch(/\d+s/);

    // Pausing job announces info toast in pre-mounted status region and job transition in announcer
    const pauseBtn = within(jobsRegion).getByRole('button', { name: /暂停/ });
    await user.click(pauseBtn);

    const statusRegion = screen.getByTestId('toast-status-region');
    await waitFor(() => {
      expect(statusRegion).toHaveTextContent('已暂停「Movies Sync」');
    });
    await waitFor(() => {
      expect(jobAnnouncer).toHaveTextContent('后台任务「Movies Sync」已暂停');
    });

    // Failed resume announces error toast in pre-mounted alert region without stealing focus
    failResume = true;
    const resumeBtn = await within(jobsRegion).findByRole('button', { name: /继续/ });
    resumeBtn.focus();
    await user.click(resumeBtn);

    const alertRegion = screen.getByTestId('toast-alert-region');
    await waitFor(() => {
      expect(alertRegion).toHaveTextContent('恢复任务失败');
    });
    expect(alertRegion.contains(document.activeElement)).toBe(false);

    // Successful resume completing the job announces completion
    failResume = false;
    await user.click(resumeBtn);
    await waitFor(() => {
      expect(jobAnnouncer).toHaveTextContent('后台任务「Movies Sync」增量同步已完成');
    });
  });

  it('guards sidebar tab navigation with confirmation dialog when workflow draft is dirty', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({ id: 'wf-guard', name: 'Guarded Flow' });

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () =>
          makeConfig({ auth: { enabled: false, username: 'admin', password: '', api_token: '' } }),
        'GET /api/workflows': () => [wf],
        'GET /api/workflows/wf-guard/runs': () => [],
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    // Navigate to Workflows tab
    const workflowsNavBtn = await screen.findByRole('button', { name: /工作流编排/ });
    await user.click(workflowsNavBtn);

    // Make workflow dirty by editing its name
    const nameInput = await screen.findByLabelText('工作流名称', {}, { timeout: 5000 });
    await user.type(nameInput, ' v2');
    expect(screen.getByText('未保存')).toBeInTheDocument();

    // Attempt to switch to Dashboard tab -> confirmation dialog appears
    await user.click(screen.getByRole('button', { name: /仪表盘/ }));
    expect(await screen.findByText('离开工作流编排')).toBeInTheDocument();

    // Decline confirmation -> stays on Workflows tab
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.getByLabelText('工作流名称')).toBeInTheDocument();

    // Attempt again and confirm -> navigates to Dashboard
    await user.click(screen.getByRole('button', { name: /仪表盘/ }));
    await user.click(await screen.findByRole('button', { name: '放弃修改并离开' }));
    await waitFor(() => {
      expect(screen.queryByLabelText('工作流名称')).not.toBeInTheDocument();
    });
  });

  it('refreshes shared config after FileManager root add/delete and OAuth URL generation', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');

    let serverConfig = makeConfig({
      auth: { enabled: false, username: 'admin', password: '', api_token: '' },
      file_manager_roots: [],
    });
    let mediaList = [
      makeMedium({
        id: 'local-default',
        medium: 'local',
        group: 'local',
        label: '本地默认',
        subtitle: '/data/default',
        drive_id: '',
        root_path: '/data/default',
        read_only: false,
        removable: false,
      }),
    ];

    const calls = installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () => serverConfig,
        'GET /api/fm/media': () => mediaList,
        'GET /api/fm/list': () => ({
          medium: 'local',
          drive_id: '',
          root_path: '/data/default',
          current_path: '/',
          read_only: false,
          breadcrumbs: [{ name: '根目录', path: '/' }],
          entries: [],
        }),
        'POST /api/fm/roots': (req: { body: { name: string; path: string } }) => {
          const added = {
            id: 'fmroot-custom',
            name: req.body.name || 'Media',
            path: req.body.path,
          };
          serverConfig = {
            ...serverConfig,
            file_manager_roots: [...(serverConfig.file_manager_roots ?? []), added],
          };
          mediaList = [
            ...mediaList,
            makeMedium({
              id: added.id,
              medium: 'local',
              group: 'local',
              label: added.name,
              subtitle: added.path,
              drive_id: '',
              root_path: added.path,
              read_only: false,
              removable: true,
            }),
          ];
          return added;
        },
        'DELETE /api/fm/roots/fmroot-custom': () => {
          serverConfig = { ...serverConfig, file_manager_roots: [] };
          mediaList = mediaList.filter((m) => m.id !== 'fmroot-custom');
          return { ok: true };
        },
        'POST /api/oauth/url': (req: { body: { redirect_uri?: string } }) => {
          serverConfig = {
            ...serverConfig,
            oauth_draft: {
              ...serverConfig.oauth_draft,
              redirect_uri: req.body.redirect_uri || 'http://127.0.0.1:53682/',
            },
          };
          return {
            url: 'https://accounts.google.com/o/oauth2/v2/auth?state=sync-cfg',
            state: 'sync-cfg',
          };
        },
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    await waitFor(() => {
      expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/config')).toHaveLength(1);
    });

    // Navigate to FileManager and add a custom local root
    await user.click(await screen.findByRole('button', { name: /文件管理/ }));
    await user.click(
      await screen.findByRole('button', { name: /添加本地目录/ }, { timeout: 10000 })
    );
    const addDialog = await screen.findByRole('dialog', {}, { timeout: 10000 });
    await user.type(within(addDialog).getByPlaceholderText(/下载目录/), 'MoviesRoot');
    await user.click(within(addDialog).getByRole('button', { name: '添加' }));

    await waitFor(() => {
      expect(calls.some((c) => c.method === 'POST' && c.url === '/api/fm/roots')).toBe(true);
      expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/config')).toHaveLength(2);
    });

    // Select the removable custom root and delete it
    const mediumSelect = await screen.findByLabelText('选择网盘或目录');
    await user.selectOptions(mediumSelect, 'fmroot-custom');
    await user.click(await screen.findByRole('button', { name: '移除该自定义快捷目录' }));
    await user.click(await screen.findByRole('button', { name: '确认移除' }));

    await waitFor(() => {
      expect(
        calls.some((c) => c.method === 'DELETE' && c.url === '/api/fm/roots/fmroot-custom')
      ).toBe(true);
      expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/config')).toHaveLength(3);
    });

    // Navigate to Accounts and generate an OAuth URL
    await user.click(screen.getByRole('button', { name: /账号授权/ }));
    await user.click(
      await screen.findByRole('button', { name: /添加 OAuth 账号/ }, { timeout: 10000 })
    );
    await user.type(
      await screen.findByPlaceholderText('xxx.apps.googleusercontent.com', {}, { timeout: 10000 }),
      'client-id-cfg'
    );
    await user.type(screen.getByLabelText(/Client Secret/), 'client-secret-cfg');
    await user.click(
      await screen.findByRole('button', { name: /打开 Google 授权页/ }, { timeout: 10000 })
    );

    await waitFor(() => {
      expect(calls.some((c) => c.method === 'POST' && c.url === '/api/oauth/url')).toBe(true);
      expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/config')).toHaveLength(4);
    });
  }, 20000);

  it('auto-defaults cloud_link_type and poll_interval_seconds when creating a task from an OpenList drive tree', async () => {
    const user = userEvent.setup();
    const savedTasks: Array<Record<string, unknown>> = [];
    const openListDrive = makeDrive({
      drive_id: 'ol-drv-1',
      remark: 'OpenList Media',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({
        host: 'https://ol.example.com',
        root_path: '/Media',
      }),
    });

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () =>
          makeConfig({
            auth: { enabled: false, username: 'admin', password: '', api_token: '' },
          }),
        'GET /api/drives': () => [openListDrive],
        'GET /api/tasks': () => [],
        'GET /api/drives/ol-drv-1/browse': () => ({
          parent_id: '',
          current_path: '/',
          items: [
            {
              id: 'ol:folder-movies',
              parent_id: '',
              name: 'Movies',
              is_dir: true,
              size: 0,
              modified_time: '',
            },
          ],
        }),
        'POST /api/tasks': (req: { body: Record<string, unknown> }) => {
          savedTasks.push(req.body);
          return { ...req.body, id: 'task-ol-1' };
        },
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    await user.click(
      await screen.findByRole('button', { name: /网盘与目录树/ }, { timeout: 10000 })
    );
    await user.click(
      await screen.findByRole('tab', { name: /目录树浏览与选目录/ }, { timeout: 10000 })
    );
    expect(await screen.findByRole('button', { name: 'Movies' }, { timeout: 10000 })).toBeVisible();
    await user.click(screen.getByRole('button', { name: '创建任务' }));

    const saveBtn = await screen.findByRole('button', { name: /保存任务/ }, { timeout: 10000 });
    await user.click(saveBtn);

    await waitFor(() => {
      expect(savedTasks).toHaveLength(1);
    });
    expect(savedTasks[0]).toMatchObject({
      drive_id: 'ol-drv-1',
      cloud_link_type: 'alist',
      cloud_base_url: 'https://ol.example.com',
      poll_interval_seconds: 0,
      realtime_webhook_enabled: false,
    });
  }, 20000);

  it('opens and closes CommandPalette via header trigger and selects system theme mode', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/');

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () =>
          makeConfig({
            auth: { enabled: false, username: 'admin', password: '', api_token: '' },
          }),
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByRole('heading', { level: 1, name: '仪表盘' })).toBeInTheDocument();

    // Open CommandPalette from header button and select system theme
    await user.click(screen.getByRole('button', { name: /跳转或执行命令/ }));
    const searchInput = await screen.findByRole(
      'combobox',
      { name: '搜索命令' },
      { timeout: 5000 }
    );
    await user.type(searchInput, '跟随系统');
    const systemOption = await screen.findByRole('option', {
      name: /跟随系统/,
    });
    await user.click(systemOption);

    await waitFor(() => {
      expect(screen.queryByRole('combobox', { name: '搜索命令' })).not.toBeInTheDocument();
    });
    expect(localStorage.getItem('strmflow_theme')).toBe('system');

    // Re-open with Meta+K and close with Escape
    fireEvent.keyDown(window, { key: 'k', metaKey: true });
    expect(
      await screen.findByRole('combobox', { name: '搜索命令' }, { timeout: 5000 })
    ).toBeInTheDocument();
    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('combobox', { name: '搜索命令' })).not.toBeInTheDocument();
    });
  });

  it('navigates from TasksPanel to Drives duplicates and Emby library audit presets cleanly', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/tasks');

    const drive = makeDrive({ drive_id: 'drv-dup-1', drive_name: 'Movies TD' });
    const task = makeTask({
      id: 'task-audit-1',
      name: 'Movies Audit Sync',
      drive_id: 'drv-dup-1',
    });

    installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/config': () =>
          makeConfig({
            auth: { enabled: false, username: 'admin', password: '', api_token: '' },
          }),
        'GET /api/drives': () => [drive],
        'GET /api/tasks': () => [task],
        'POST /api/tasks/task-audit-1/run/start': () => ({
          started: true,
          job_id: 'job-audit-1',
          message: '已启动后台同步',
        }),
        'GET /api/tasks/runs/job-audit-1': () => ({
          job_id: 'job-audit-1',
          task_id: 'task-audit-1',
          task_name: 'Movies Audit Sync',
          status: 'completed',
          stats: {
            task_id: 'task-audit-1',
            task_name: 'Movies Audit Sync',
            mode: 'full_tree',
            dry_run: false,
            scanned_media: 10,
            strm_created: 2,
            strm_updated: 0,
            strm_unchanged: 8,
            strm_deleted: 0,
            metadata_copied: 0,
            duplicate_conflicts_skipped: 1,
            duplicate_conflicts: [
              {
                rel_path: 'Movies/Dup.mkv',
                file_ids: ['f1', 'f2'],
                reason: '同名目录冲突',
                skipped: true,
              },
            ],
            circuit_breaker_tripped: false,
            pending_approval_id: null,
            duration_ms: 120,
            sample_actions: [],
            errors: [],
          },
          error: null,
          finished_at: '2026-01-01T00:01:00Z',
        }),
        'GET /api/drives/drv-dup-1/duplicates': () => ({
          drive_id: 'drv-dup-1',
          groups: [],
          total_groups: 0,
          total_extra_files: 0,
        }),
        'GET /api/emby/servers': () => [],
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('heading', { level: 1, name: '同步任务' }, { timeout: 5000 })
    ).toBeInTheDocument();

    // Open row action menu and jump to Emby library audit for this task
    const rowMenuBtn = await screen.findByRole(
      'button',
      { name: '更多任务操作：Movies Audit Sync' },
      { timeout: 5000 }
    );
    await user.click(rowMenuBtn);
    const auditMenuItem = await screen.findByRole('menuitem', { name: '媒体库体检' });
    await user.click(auditMenuItem);

    expect(
      await screen.findByRole('heading', { level: 1, name: '媒体服务器' }, { timeout: 5000 })
    ).toBeInTheDocument();

    // Return to Tasks, run sync to open report modal, and jump to Drives duplicate-file cleanup
    const nav = screen.getByRole('navigation', { name: '主导航' });
    await user.click(within(nav).getByRole('button', { name: /同步任务/ }));
    expect(
      await screen.findByRole('heading', { level: 1, name: '同步任务' }, { timeout: 5000 })
    ).toBeInTheDocument();

    await user.click(await screen.findByRole('button', { name: '树同步' }, { timeout: 5000 }));
    const dupJumpBtn = await screen.findByRole(
      'button',
      { name: /去合并同名文件夹/ },
      { timeout: 5000 }
    );
    await user.click(dupJumpBtn);

    expect(
      await screen.findByRole('heading', { level: 1, name: '网盘与目录树' }, { timeout: 5000 })
    ).toBeInTheDocument();
  }, 20000);
});
