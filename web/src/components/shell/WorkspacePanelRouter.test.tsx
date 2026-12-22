import { Suspense, useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ModuleTabKey } from '../../types';
import { notify } from '../../stores/toastStore';
import { makeAccount, makeConfig, makeDrive, makePool, makeTask } from '../../test/fixtures';
import { PanelErrorBoundary } from './PanelErrorBoundary';
import { ViewSkeleton, WorkspacePanelRouter } from './WorkspacePanelRouter';
import { createRetryableLazy } from './retryableLazy';

const panelState = vi.hoisted(() => ({
  throwOnTasks: false,
}));

const panelCalls = vi.hoisted(() => ({
  dashboard: vi.fn(),
  accounts: vi.fn(),
  drives: vi.fn(),
  files: vi.fn(),
  tasks: vi.fn(),
  workflows: vi.fn(),
  storage: vi.fn(),
  emby: vi.fn(),
  notify: vi.fn(),
  records: vi.fn(),
  logs: vi.fn(),
  settings: vi.fn(),
}));

vi.mock('../DashboardPanel', () => ({
  DashboardPanel: (props: Record<string, unknown>) => {
    panelCalls.dashboard(props);
    return <div data-testid="panel-dashboard">DashboardPanel</div>;
  },
}));
vi.mock('../OAuthStudioPanel', () => ({
  OAuthStudioPanel: (props: Record<string, unknown>) => {
    panelCalls.accounts(props);
    return <div data-testid="panel-accounts">OAuthStudioPanel</div>;
  },
}));
vi.mock('../DrivesPanel', () => ({
  DrivesPanel: (props: Record<string, unknown>) => {
    panelCalls.drives(props);
    return <div data-testid="panel-drives">DrivesPanel</div>;
  },
}));
vi.mock('../FileManagerPanel', () => ({
  FileManagerPanel: (props: Record<string, unknown>) => {
    panelCalls.files(props);
    return <div data-testid="panel-files">FileManagerPanel</div>;
  },
}));
vi.mock('../TasksPanel', () => ({
  TasksPanel: (props: Record<string, unknown>) => {
    if (panelState.throwOnTasks) {
      throw new Error('Tasks render boom');
    }
    panelCalls.tasks(props);
    return <div data-testid="panel-tasks">TasksPanel</div>;
  },
}));
vi.mock('../workflows', () => ({
  WorkflowsPanel: (props: Record<string, unknown>) => {
    panelCalls.workflows(props);
    return <div data-testid="panel-workflows">WorkflowsPanel</div>;
  },
}));
vi.mock('../StoragePanel', () => ({
  StoragePanel: (props: Record<string, unknown>) => {
    panelCalls.storage(props);
    return <div data-testid="panel-storage">StoragePanel</div>;
  },
}));
vi.mock('../EmbyPluginPanel', () => ({
  EmbyPluginPanel: (props: Record<string, unknown>) => {
    panelCalls.emby(props);
    return <div data-testid="panel-emby">EmbyPluginPanel</div>;
  },
}));
vi.mock('../notify-pipelines', () => ({
  NotifyPipelinesPanel: (props: Record<string, unknown>) => {
    panelCalls.notify(props);
    return <div data-testid="panel-notify">NotifyPipelinesPanel</div>;
  },
}));
vi.mock('../logs-center/ExecutionRecordsView', () => ({
  ExecutionRecordsView: (props: Record<string, unknown>) => {
    panelCalls.records(props);
    return <div data-testid="panel-records">ExecutionRecordsView</div>;
  },
}));
vi.mock('../logs-center/LiveLogsView', () => ({
  LiveLogsView: (props: Record<string, unknown>) => {
    panelCalls.logs(props);
    return <div data-testid="panel-logs">LiveLogsView</div>;
  },
}));
vi.mock('../system-settings', () => ({
  SystemSettingsPanel: (props: Record<string, unknown>) => {
    panelCalls.settings(props);
    return <div data-testid="panel-settings">SystemSettingsPanel</div>;
  },
}));

function makeRouterProps(
  overrides: {
    activeTab?: ModuleTabKey;
    bootstrap?: Partial<React.ComponentProps<typeof WorkspacePanelRouter>['bootstrap']>;
    domainData?: Partial<React.ComponentProps<typeof WorkspacePanelRouter>['domainData']>;
    presets?: Partial<React.ComponentProps<typeof WorkspacePanelRouter>['presets']>;
    actions?: Partial<React.ComponentProps<typeof WorkspacePanelRouter>['actions']>;
  } = {}
): React.ComponentProps<typeof WorkspacePanelRouter> {
  return {
    activeTab: overrides.activeTab ?? 'dashboard',
    bootstrap: {
      config: makeConfig(),
      error: null,
      loading: false,
      onRetry: vi.fn(),
      ...overrides.bootstrap,
    },
    domainData: {
      accounts: [makeAccount()],
      pools: [makePool()],
      accountHealth: [],
      accountDriveRoles: [],
      drives: [makeDrive()],
      tasks: [makeTask()],
      ...overrides.domainData,
    },
    presets: {
      taskDraft: makeTask({ id: 'preset-task' }),
      dupDriveId: 'drv-preset',
      ...overrides.presets,
    },
    actions: {
      onNavigate: vi.fn(),
      onSaveConfig: vi.fn().mockResolvedValue(undefined),
      onRefreshConfig: vi.fn().mockResolvedValue(undefined),
      onTriggerJobPoll: vi.fn(),
      onRefreshDashboard: vi.fn().mockResolvedValue(undefined),
      onRefreshAccounts: vi.fn().mockResolvedValue(undefined),
      onRefreshDrives: vi.fn().mockResolvedValue(undefined),
      onRefreshFiles: vi.fn().mockResolvedValue(undefined),
      onRefreshTasks: vi.fn().mockResolvedValue(undefined),
      onClearPresetDupDriveId: vi.fn(),
      onCreateTaskFromFolders: vi.fn(),
      onClearPresetDraft: vi.fn(),
      onOpenDriveDuplicates: vi.fn(),
      ...overrides.actions,
    },
  };
}

describe('WorkspacePanelRouter', () => {
  beforeEach(() => {
    panelState.throwOnTasks = false;
    Object.values(panelCalls).forEach((fn) => fn.mockClear());
  });

  afterEach(() => {
    panelState.throwOnTasks = false;
    vi.restoreAllMocks();
  });

  it('renders accessible ViewSkeleton when config is null without bootstrapError', async () => {
    const { container } = render(
      <WorkspacePanelRouter {...makeRouterProps({ bootstrap: { config: null, error: null } })} />
    );

    const status = screen.getByRole('status', { name: '加载中' });
    expect(status).toHaveAttribute('aria-busy', 'true');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders ViewSkeleton standalone with status and aria-busy semantics', () => {
    render(<ViewSkeleton />);
    const status = screen.getByRole('status', { name: '加载中' });
    expect(status).toHaveAttribute('aria-busy', 'true');
  });

  it('renders bootstrap error card with retry button and disabled loading state', async () => {
    const user = userEvent.setup();
    const onRetryBootstrap = vi.fn();

    const { container, rerender } = render(
      <WorkspacePanelRouter
        {...makeRouterProps({
          bootstrap: {
            config: null,
            error: '502 Bad Gateway',
            loading: false,
            onRetry: onRetryBootstrap,
          },
        })}
      />
    );

    expect(screen.getByRole('heading', { level: 2, name: '初始化加载失败' })).toBeInTheDocument();
    expect(screen.getByText('502 Bad Gateway')).toBeInTheDocument();

    const retryBtn = screen.getByRole('button', { name: '重试' });
    expect(retryBtn).toBeEnabled();
    await user.click(retryBtn);
    expect(onRetryBootstrap).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(
      <WorkspacePanelRouter
        {...makeRouterProps({
          bootstrap: {
            config: null,
            error: '502 Bad Gateway',
            loading: true,
            onRetry: onRetryBootstrap,
          },
        })}
      />
    );
    expect(screen.getByRole('button', { name: '重试中...' })).toBeDisabled();
  });

  it('routes every ModuleTabKey to its lazy panel and forwards expected props', async () => {
    const baseProps = makeRouterProps();

    const cases: Array<{
      tab: ModuleTabKey;
      testId: string;
      spy: ReturnType<typeof vi.fn>;
      expectedProps: Record<string, unknown>;
    }> = [
      {
        tab: 'dashboard',
        testId: 'panel-dashboard',
        spy: panelCalls.dashboard,
        expectedProps: {
          config: baseProps.bootstrap.config,
          drives: baseProps.domainData.drives,
          tasks: baseProps.domainData.tasks,
          approvals: [],
          accountHealth: baseProps.domainData.accountHealth,
          onOpenApprovalsModal: undefined,
          onNavigate: baseProps.actions.onNavigate,
          onRefreshAll: baseProps.actions.onRefreshDashboard,
          notify,
        },
      },
      {
        tab: 'accounts',
        testId: 'panel-accounts',
        spy: panelCalls.accounts,
        expectedProps: {
          config: baseProps.bootstrap.config,
          accounts: baseProps.domainData.accounts,
          pools: baseProps.domainData.pools,
          accountHealth: baseProps.domainData.accountHealth,
          accountDriveRoles: baseProps.domainData.accountDriveRoles,
          drives: baseProps.domainData.drives,
          onTriggerJobPoll: baseProps.actions.onTriggerJobPoll,
          onRefreshConfig: baseProps.actions.onRefreshConfig,
          onRefreshAll: baseProps.actions.onRefreshAccounts,
          notify,
        },
      },
      {
        tab: 'drives',
        testId: 'panel-drives',
        spy: panelCalls.drives,
        expectedProps: {
          drives: baseProps.domainData.drives,
          accounts: baseProps.domainData.accounts,
          pools: baseProps.domainData.pools,
          accountDriveRoles: baseProps.domainData.accountDriveRoles,
          presetDupDriveId: baseProps.presets.dupDriveId,
          onClearPresetDupDriveId: baseProps.actions.onClearPresetDupDriveId,
          onRefreshAll: baseProps.actions.onRefreshDrives,
          onTriggerJobPoll: baseProps.actions.onTriggerJobPoll,
          onCreateTaskFromFolders: baseProps.actions.onCreateTaskFromFolders,
          notify,
        },
      },
      {
        tab: 'files',
        testId: 'panel-files',
        spy: panelCalls.files,
        expectedProps: {
          tasks: baseProps.domainData.tasks,
          drives: baseProps.domainData.drives,
          onRefreshConfig: baseProps.actions.onRefreshConfig,
          onRefreshAll: baseProps.actions.onRefreshFiles,
          notify,
        },
      },
      {
        tab: 'tasks',
        testId: 'panel-tasks',
        spy: panelCalls.tasks,
        expectedProps: {
          tasks: baseProps.domainData.tasks,
          drives: baseProps.domainData.drives,
          pools: baseProps.domainData.pools,
          accounts: baseProps.domainData.accounts,
          config: baseProps.bootstrap.config,
          presetDraft: baseProps.presets.taskDraft,
          onClearPresetDraft: baseProps.actions.onClearPresetDraft,
          onOpenDriveDuplicates: baseProps.actions.onOpenDriveDuplicates,
          onRefreshAll: baseProps.actions.onRefreshTasks,
          onTriggerJobPoll: baseProps.actions.onTriggerJobPoll,
          notify,
        },
      },
      {
        tab: 'workflows',
        testId: 'panel-workflows',
        spy: panelCalls.workflows,
        expectedProps: {
          config: baseProps.bootstrap.config,
          drives: baseProps.domainData.drives,
          tasks: baseProps.domainData.tasks,
          onTriggerJobPoll: baseProps.actions.onTriggerJobPoll,
          notify,
        },
      },
      {
        tab: 'records',
        testId: 'panel-records',
        spy: panelCalls.records,
        expectedProps: {
          notify,
        },
      },
      {
        tab: 'storage',
        testId: 'panel-storage',
        spy: panelCalls.storage,
        expectedProps: {
          config: baseProps.bootstrap.config,
          tasks: baseProps.domainData.tasks,
          onSaveConfig: baseProps.actions.onSaveConfig,
          notify,
        },
      },
      {
        tab: 'emby',
        testId: 'panel-emby',
        spy: panelCalls.emby,
        expectedProps: {
          config: baseProps.bootstrap.config,
          tasks: baseProps.domainData.tasks,
          onSaveConfig: baseProps.actions.onSaveConfig,
          notify,
        },
      },
      {
        tab: 'notify',
        testId: 'panel-notify',
        spy: panelCalls.notify,
        expectedProps: {
          config: baseProps.bootstrap.config,
          onSaveConfig: baseProps.actions.onSaveConfig,
          notify,
        },
      },
      {
        tab: 'settings',
        testId: 'panel-settings',
        spy: panelCalls.settings,
        expectedProps: {
          config: baseProps.bootstrap.config,
          onSaveConfig: baseProps.actions.onSaveConfig,
          notify,
        },
      },
      {
        tab: 'logs',
        testId: 'panel-logs',
        spy: panelCalls.logs,
        expectedProps: {
          notify,
        },
      },
    ];

    const { rerender } = render(<WorkspacePanelRouter {...baseProps} activeTab="dashboard" />);

    for (const c of cases) {
      c.spy.mockClear();
      rerender(<WorkspacePanelRouter {...baseProps} activeTab={c.tab} />);
      const panelEl = await screen.findByTestId(c.testId);
      expect(panelEl).toBeInTheDocument();
      expect(panelEl.parentElement).toHaveClass('animate-view-enter');
      expect(c.spy).toHaveBeenCalledTimes(1);
      expect(c.spy.mock.calls[0][0]).toEqual(c.expectedProps);
    }
  });

  it('catches panel render crashes in PanelErrorBoundary, offers recovery actions, and clears on tab switch', async () => {
    const user = userEvent.setup();
    vi.spyOn(console, 'error').mockImplementation(() => {});
    panelState.throwOnTasks = true;

    const onNavigate = vi.fn();
    const props = makeRouterProps({ activeTab: 'tasks', actions: { onNavigate } });
    const { container, rerender } = render(<WorkspacePanelRouter {...props} />);

    expect(
      await screen.findByRole('heading', { level: 2, name: '同步任务 加载失败' })
    ).toBeInTheDocument();
    expect(screen.getByText('Tasks render boom')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '刷新页面' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '返回仪表盘' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '重试加载' })).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    await user.click(screen.getByRole('button', { name: '返回仪表盘' }));
    expect(onNavigate).toHaveBeenCalledWith('dashboard');

    // Retry recovers the same panel once the error condition clears
    panelState.throwOnTasks = false;
    await user.click(screen.getByRole('button', { name: '重试加载' }));
    expect(await screen.findByTestId('panel-tasks')).toBeInTheDocument();

    // Switching activeTab clears the error boundary automatically
    panelState.throwOnTasks = true;
    rerender(<WorkspacePanelRouter {...props} activeTab="dashboard" />);
    expect(await screen.findByTestId('panel-dashboard')).toBeInTheDocument();

    rerender(<WorkspacePanelRouter {...props} activeTab="tasks" />);
    expect(
      await screen.findByRole('heading', { level: 2, name: '同步任务 加载失败' })
    ).toBeInTheDocument();

    rerender(<WorkspacePanelRouter {...props} activeTab="dashboard" />);
    expect(await screen.findByTestId('panel-dashboard')).toBeInTheDocument();
    expect(
      screen.queryByRole('heading', { level: 2, name: '同步任务 加载失败' })
    ).not.toBeInTheDocument();
  });

  it('retries a rejected lazy chunk import on clicking 重试加载 and renders once the second attempt succeeds', async () => {
    const user = userEvent.setup();
    vi.spyOn(console, 'error').mockImplementation(() => {});

    const loader = vi
      .fn<() => Promise<{ default: React.ComponentType }>>()
      .mockRejectedValueOnce(
        new Error('ChunkLoadError: Failed to fetch dynamically imported module')
      )
      .mockResolvedValueOnce({
        default: function RecoveredPanel() {
          return <div data-testid="recovered-lazy-panel">Recovered</div>;
        },
      });

    const retryable = createRetryableLazy(loader);

    function Harness() {
      const [attempt, setAttempt] = useState(0);
      const LazyView = retryable.getComponent();
      return (
        <PanelErrorBoundary
          activeTab="tasks"
          panelLabel="同步任务"
          onError={() => retryable.reset()}
          onRetry={() => {
            retryable.reset();
            setAttempt((n) => n + 1);
          }}
          onGoDashboard={vi.fn()}
        >
          <Suspense fallback={<ViewSkeleton />}>
            <div key={attempt}>
              <LazyView />
            </div>
          </Suspense>
        </PanelErrorBoundary>
      );
    }

    render(<Harness />);

    expect(
      await screen.findByRole('heading', { level: 2, name: '同步任务 加载失败' })
    ).toBeInTheDocument();
    expect(
      screen.getByText('ChunkLoadError: Failed to fetch dynamically imported module')
    ).toBeInTheDocument();
    expect(loader).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '重试加载' }));
    expect(await screen.findByTestId('recovered-lazy-panel')).toBeInTheDocument();
    expect(loader).toHaveBeenCalledTimes(2);
  });

  it('catches lazy-chunk load rejections in PanelErrorBoundary and recovers when switching tabs', async () => {
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});

    try {
      vi.resetModules();
      vi.doMock('../StoragePanel', () => ({
        get StoragePanel() {
          throw new TypeError('Failed to fetch dynamically imported module: StoragePanel-chunk.js');
        },
      }));
      vi.doMock('../DashboardPanel', () => ({
        DashboardPanel: () => <div data-testid="isolated-dashboard">DashboardOK</div>,
      }));

      const { WorkspacePanelRouter: FreshRouter } = await import('./WorkspacePanelRouter');
      const baseProps = makeRouterProps();

      const { rerender } = render(
        <div>
          <header>顶部导航</header>
          <FreshRouter {...baseProps} activeTab="storage" />
        </div>
      );

      expect(
        await screen.findByRole('heading', { level: 2, name: '挂载与缓存 加载失败' })
      ).toBeInTheDocument();
      expect(
        screen.getByText(/Failed to fetch dynamically imported module: StoragePanel-chunk\.js/)
      ).toBeInTheDocument();
      expect(screen.getByText('顶部导航')).toBeInTheDocument();

      rerender(
        <div>
          <header>顶部导航</header>
          <FreshRouter {...baseProps} activeTab="dashboard" />
        </div>
      );
      expect(await screen.findByTestId('isolated-dashboard')).toBeInTheDocument();
      expect(screen.queryByText('挂载与缓存 加载失败')).not.toBeInTheDocument();
    } finally {
      vi.doUnmock('../StoragePanel');
      vi.doUnmock('../DashboardPanel');
      vi.resetModules();
      consoleErrorSpy.mockRestore();
    }
  });
});
