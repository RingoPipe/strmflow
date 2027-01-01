import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { App } from './App';
import { req, resetServerBuildTrackerForTest } from './api/client';
import { ConfirmProvider } from './components/ui/ConfirmDialog';
import {
  installFetchRouter,
  type MockRouteHandler,
  makeAccount,
  makeConfig,
  makeDrive,
  makeOverview,
  makeTask,
  makeWorkflow,
} from './test/fixtures';

const mockFlags = vi.hoisted(() => ({
  crashTasksPanel: false,
}));

vi.mock('./components/TasksPanel', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./components/TasksPanel')>();
  return {
    ...actual,
    TasksPanel: (props: React.ComponentProps<typeof actual.TasksPanel>) => {
      if (mockFlags.crashTasksPanel) {
        throw new Error('ChunkLoadError: Failed to fetch dynamically imported module');
      }
      return <actual.TasksPanel {...props} />;
    },
  };
});

function buildRoutes(overrides: Record<string, MockRouteHandler> = {}) {
  return {
    'GET /api/overview': () => makeOverview(),
    'GET /api/config': () =>
      makeConfig({ auth: { enabled: false, username: 'admin', password: '', api_token: '' } }),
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

describe('App shell resilience: panel error boundary, scroll reset, and history rollback', () => {
  afterEach(() => {
    mockFlags.crashTasksPanel = false;
    window.history.replaceState(null, '', '/');
  });

  it('isolates panel crash inside main while keeping navigation and header interactive, and clears on tab switch', async () => {
    const user = userEvent.setup();
    const consoleErrSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    try {
      window.history.replaceState(null, '', '/');
      installFetchRouter(buildRoutes());

      render(
        <ConfirmProvider>
          <App />
        </ConfirmProvider>
      );

      expect(
        await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
      ).toBeInTheDocument();

      mockFlags.crashTasksPanel = true;
      const nav = screen.getByRole('navigation', { name: '主导航' });
      await user.click(within(nav).getByRole('button', { name: /同步任务/ }));

      const main = screen.getByRole('main');
      const alertCard = await within(main).findByRole('alert', {}, { timeout: 5000 });
      expect(
        within(alertCard).getByRole('heading', { level: 2, name: '同步任务 加载失败' })
      ).toBeInTheDocument();
      expect(
        within(alertCard).getByText('ChunkLoadError: Failed to fetch dynamically imported module')
      ).toBeInTheDocument();

      // Header and navigation remain visible and interactive
      expect(screen.getByRole('banner')).toBeInTheDocument();
      expect(screen.getByRole('navigation', { name: '主导航' })).toBeInTheDocument();

      // Clicking another tab clears the panel error boundary without reloading
      await user.click(within(nav).getByRole('button', { name: '仪表盘' }));
      await waitFor(() => {
        expect(
          screen.queryByRole('heading', { level: 2, name: '同步任务 加载失败' })
        ).not.toBeInTheDocument();
      });
      expect(
        await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
      ).toBeInTheDocument();
    } finally {
      consoleErrSpy.mockRestore();
    }
  });

  it('resets main container scrollTop to 0 on tab switch without breaking skip-to-main focus', async () => {
    const user = userEvent.setup();
    window.history.replaceState(null, '', '/');
    installFetchRouter(buildRoutes());

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
    ).toBeInTheDocument();

    const main = screen.getByRole('main');
    main.scrollTop = 420;
    expect(main.scrollTop).toBe(420);

    const nav = screen.getByRole('navigation', { name: '主导航' });
    await user.click(within(nav).getByRole('button', { name: /同步任务/ }));
    expect(
      await screen.findByRole('heading', { level: 1, name: '同步任务' }, { timeout: 5000 })
    ).toBeInTheDocument();
    expect(main.scrollTop).toBe(0);

    const skipLink = screen.getByRole('link', { name: '跳至主内容' });
    await user.click(skipLink);
    expect(main).toHaveFocus();
  });

  it('preserves dirty tab and adjacent history entry via history.go when canceling browser Back popstate', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({ id: 'wf-hist', name: 'History Flow' });
    window.history.replaceState(null, '', '/');

    installFetchRouter(
      buildRoutes({
        'GET /api/workflows': () => [wf],
        'GET /api/workflows/wf-hist/runs': () => [],
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
    ).toBeInTheDocument();
    expect(window.history.state).toEqual({ tab: 'dashboard', historyIdx: 0 });

    const nav = screen.getByRole('navigation', { name: '主导航' });
    await user.click(within(nav).getByRole('button', { name: /工作流编排/ }));

    const nameInput = await screen.findByLabelText('工作流名称', {}, { timeout: 5000 });
    expect(window.history.state).toEqual({ tab: 'workflows', historyIdx: 1 });

    await user.type(nameInput, ' draft');
    expect(screen.getByText('未保存')).toBeInTheDocument();

    const goSpy = vi.spyOn(window.history, 'go').mockImplementation(() => {});
    const replaceSpy = vi.spyOn(window.history, 'replaceState');
    try {
      // Simulate browser Back to dashboard (historyIdx: 0)
      replaceSpy.mockClear();
      window.history.replaceState({ tab: 'dashboard', historyIdx: 0 }, '', '/');
      replaceSpy.mockClear();
      act(() => {
        window.dispatchEvent(new PopStateEvent('popstate'));
      });

      expect(await screen.findByText('离开工作流编排')).toBeInTheDocument();

      // Decline leaving -> rolls back via history.go(1) without overwriting adjacent entry
      await user.click(screen.getByRole('button', { name: '取消' }));

      await waitFor(() => {
        expect(goSpy).toHaveBeenCalledWith(1);
      });
      expect(replaceSpy).not.toHaveBeenCalled();
      expect(screen.getByLabelText('工作流名称')).toHaveValue('History Flow draft');
    } finally {
      goSpy.mockRestore();
      replaceSpy.mockRestore();
    }
  });

  it('does not prematurely roll back on hash-mode popstate + hashchange pair while confirmLeave is open', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({ id: 'wf-hash', name: 'Hash Flow' });
    window.history.replaceState(null, '', '/sub/#/');

    installFetchRouter(
      buildRoutes({
        'GET /api/workflows': () => [wf],
        'GET /api/workflows/wf-hash/runs': () => [],
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
    ).toBeInTheDocument();
    expect(window.history.state).toEqual({ tab: 'dashboard', historyIdx: 0 });

    const nav = screen.getByRole('navigation', { name: '主导航' });
    await user.click(within(nav).getByRole('button', { name: /工作流编排/ }));

    const nameInput = await screen.findByLabelText('工作流名称', {}, { timeout: 5000 });
    expect(window.location.hash).toBe('#/workflows');
    expect(window.history.state).toEqual({ tab: 'workflows', historyIdx: 1 });

    await user.type(nameInput, ' dirty');
    expect(screen.getByText('未保存')).toBeInTheDocument();

    const goSpy = vi.spyOn(window.history, 'go').mockImplementation(() => {});
    try {
      // Simulate hash-mode Back: popstate followed immediately by hashchange
      window.history.replaceState({ tab: 'dashboard', historyIdx: 0 }, '', '/sub/#/');
      act(() => {
        window.dispatchEvent(new PopStateEvent('popstate'));
        window.dispatchEvent(new HashChangeEvent('hashchange'));
      });

      expect(await screen.findByText('离开工作流编排')).toBeInTheDocument();
      // Must NOT roll back while modal is still open
      expect(goSpy).not.toHaveBeenCalled();

      // Confirm leaving -> switches UI to dashboard and stays at #/ (historyIdx: 0)
      await user.click(screen.getByRole('button', { name: '放弃修改并离开' }));
      expect(
        await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
      ).toBeInTheDocument();
      expect(window.location.hash).toBe('#/');
      expect(window.history.state).toEqual({ tab: 'dashboard', historyIdx: 0 });
      expect(goSpy).not.toHaveBeenCalled();
    } finally {
      goSpy.mockRestore();
    }
  });

  it('reconciles URL and rolls back re-entrant Back/Forward hops while confirmLeave is open', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({ id: 'wf-reentrant', name: 'Reentrant Flow' });
    window.history.replaceState(null, '', '/');

    installFetchRouter(
      buildRoutes({
        'GET /api/workflows': () => [wf],
        'GET /api/workflows/wf-reentrant/runs': () => [],
      })
    );

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(
      await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
    ).toBeInTheDocument();
    const nav = screen.getByRole('navigation', { name: '主导航' });
    await user.click(within(nav).getByRole('button', { name: /工作流编排/ }));

    const nameInput = await screen.findByLabelText('工作流名称', {}, { timeout: 5000 });
    await user.type(nameInput, ' dirty');
    expect(screen.getByText('未保存')).toBeInTheDocument();

    const goSpy = vi.spyOn(window.history, 'go').mockImplementation(() => {});
    try {
      // Initial Back from workflows (idx 1) to dashboard (idx 0) opens confirmLeave
      window.history.replaceState({ tab: 'dashboard', historyIdx: 0 }, '', '/');
      act(() => {
        window.dispatchEvent(new PopStateEvent('popstate'));
      });
      expect(await screen.findByText('离开工作流编排')).toBeInTheDocument();

      // Re-entrant Forward back to workflows (idx 1) while confirmLeave is still open
      window.history.replaceState({ tab: 'workflows', historyIdx: 1 }, '', '/workflows');
      act(() => {
        window.dispatchEvent(new PopStateEvent('popstate'));
      });
      // Rolls back re-entrant hop toward pending target (idx 0), NOT old tab (idx 1)
      expect(goSpy).toHaveBeenCalledWith(-1);

      // Even if history.go was a no-op (URL still /workflows), confirming reconciles URL to /
      await user.click(screen.getByRole('button', { name: '放弃修改并离开' }));
      expect(
        await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
      ).toBeInTheDocument();
      expect(window.location.pathname).toBe('/');
    } finally {
      goSpy.mockRestore();
    }
  });

  it('defers reload and shows update banner when dirty, and reloads once automatically when clean', async () => {
    const user = userEvent.setup();
    resetServerBuildTrackerForTest();
    window.sessionStorage.clear();

    const originalLocation = window.location;
    const reloadSpy = vi.fn();
    Object.defineProperty(window, 'location', {
      configurable: true,
      value: { ...originalLocation, reload: reloadSpy },
    });

    const wf = makeWorkflow({
      id: 'wf-build-guard',
      name: 'Build Guard Workflow',
    });

    let currentBuild = 'build-1';
    const withBuildHeader = (body: unknown) =>
      new Response(JSON.stringify(body), {
        status: 200,
        headers: {
          'Content-Type': 'application/json',
          'x-strmflow-build': currentBuild,
        },
      });

    try {
      installFetchRouter(
        buildRoutes({
          'GET /api/overview': () => withBuildHeader(makeOverview()),
          'GET /api/workflows': () => withBuildHeader([wf]),
          'GET /api/workflows/wf-build-guard/runs': () => withBuildHeader([]),
        })
      );

      const { unmount } = render(
        <ConfirmProvider>
          <App />
        </ConfirmProvider>
      );

      expect(
        await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
      ).toBeInTheDocument();
      const nav = screen.getByRole('navigation', { name: '主导航' });
      await user.click(within(nav).getByRole('button', { name: /工作流编排/ }));

      const nameInput = await screen.findByLabelText('工作流名称', {}, { timeout: 5000 });
      await user.type(nameInput, ' unsaved');
      expect(screen.getByText('未保存')).toBeInTheDocument();

      // Server upgrades while form is dirty: must NOT reload automatically
      currentBuild = 'build-2';
      await act(async () => {
        await req('/api/overview');
      });

      expect(reloadSpy).not.toHaveBeenCalled();
      const banner = await screen.findByRole('status', { name: '版本更新提示' });
      expect(within(banner).getByText(/服务端已更新至新版本/)).toBeInTheDocument();

      // Clicking manual refresh triggers reload
      await user.click(within(banner).getByRole('button', { name: '立即刷新' }));
      expect(reloadSpy).toHaveBeenCalledTimes(1);
      unmount();

      // When clean, a build change reloads once automatically
      reloadSpy.mockClear();
      resetServerBuildTrackerForTest();
      window.sessionStorage.clear();
      currentBuild = 'build-10';

      render(
        <ConfirmProvider>
          <App />
        </ConfirmProvider>
      );
      expect(
        await screen.findByRole('heading', { level: 1, name: '仪表盘' }, { timeout: 5000 })
      ).toBeInTheDocument();

      currentBuild = 'build-11';
      await act(async () => {
        await req('/api/overview');
      });
      expect(reloadSpy).toHaveBeenCalledTimes(1);
    } finally {
      Object.defineProperty(window, 'location', {
        configurable: true,
        value: originalLocation,
      });
      resetServerBuildTrackerForTest();
      window.sessionStorage.clear();
    }
  });
});
