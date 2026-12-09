import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { App } from './App';
import { getStoredToken, setStoredToken } from './api';
import { MockEventSource } from './test/setup';
import {
  installFetchRouter,
  jsonResponse,
  makeAccount,
  makeApproval,
  makeConfig,
  makeDrive,
  makeOverview,
  makeTask,
} from './test/fixtures';

function buildBootstrapRoutes(overrides: Record<string, any> = {}) {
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
    ...overrides,
  };
}

describe('App auth gate, SSE token attachment, logout, and circuit-breaker approvals', () => {
  it('shows login gate on HTTP 401, surfaces login errors, stores token on login, attaches SSE token, and clears token on logout', async () => {
    const user = userEvent.setup();
    let authed = false;

    const calls = installFetchRouter(
      buildBootstrapRoutes({
        'GET /api/overview': () =>
          authed ? makeOverview() : jsonResponse({ error: 'unauthorized' }, 401),
        'POST /api/auth/login': (req: { body: { username: string; password: string } }) => {
          if (req.body.password !== 'correct-pass') {
            return jsonResponse({ error: '用户名或密码错误' }, 400);
          }
          authed = true;
          return { token: 'tok+abc/123', username: req.body.username };
        },
      })
    );

    render(<App />);

    // 401 during bootstrap triggers the login screen
    expect(await screen.findByText('StrmFlow 登录')).toBeInTheDocument();

    // Failed login shows error message
    const passInput = screen.getByPlaceholderText('密码');
    await user.type(passInput, 'wrong-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));
    expect(await screen.findByText('用户名或密码错误')).toBeInTheDocument();
    expect(getStoredToken()).toBe('');

    // Successful login stores token, leaves auth gate, and opens SSE with encoded token
    await user.clear(passInput);
    await user.type(passInput, 'correct-pass');
    await user.click(screen.getByRole('button', { name: '登录' }));

    await waitFor(() => {
      expect(screen.queryByText('StrmFlow 登录')).not.toBeInTheDocument();
    });
    expect(getStoredToken()).toBe('tok+abc/123');

    const loginCalls = calls.filter((c) => c.method === 'POST' && c.url === '/api/auth/login');
    expect(loginCalls[1].body).toEqual({ username: 'admin', password: 'correct-pass' });

    await waitFor(() => {
      const authedEs = MockEventSource.instances.find((es) =>
        es.url.includes(`token=${encodeURIComponent('tok+abc/123')}`)
      );
      expect(authedEs).toBeDefined();
      expect(authedEs?.url).toBe(`/api/events?token=${encodeURIComponent('tok+abc/123')}`);
    });

    // Logout clears token, closes SSE, and returns to login screen
    const logoutBtn = await screen.findByRole('button', { name: /退出/ });
    await user.click(logoutBtn);

    expect(await screen.findByText('StrmFlow 登录')).toBeInTheDocument();
    expect(getStoredToken()).toBe('');
    const lastEs = MockEventSource.instances[MockEventSource.instances.length - 1];
    expect(lastEs.closed).toBe(true);
  });

  it('opens circuit-breaker modal and supports approving and rejecting pending deletion batches', async () => {
    const user = userEvent.setup();
    setStoredToken('valid-token');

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

    render(<App />);

    // Pending approval badge appears in header
    const badgeBtn = await screen.findByRole('button', { name: /待确认删除/ });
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
      expect(
        calls.some((c) => c.method === 'DELETE' && c.url === '/api/approvals/batch-2')
      ).toBe(true);
    });
    expect(await screen.findByText('暂无待确认的删除批次')).toBeInTheDocument();
  });
});
