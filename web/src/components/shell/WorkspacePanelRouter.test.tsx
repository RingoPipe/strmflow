import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { ModuleTabKey } from '../../types';
import { notify } from '../../stores/toastStore';
import { makeAccount, makeConfig, makeDrive, makePool, makeTask } from '../../test/fixtures';
import { ViewSkeleton, WorkspacePanelRouter } from './WorkspacePanelRouter';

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
    panelCalls.tasks(props);
    return <div data-testid="panel-tasks">TasksPanel</div>;
  },
}));
vi.mock('../WorkflowsPanel', () => ({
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
vi.mock('../NotifyPipelinesPanel', () => ({
  NotifyPipelinesPanel: (props: Record<string, unknown>) => {
    panelCalls.notify(props);
    return <div data-testid="panel-notify">NotifyPipelinesPanel</div>;
  },
}));
vi.mock('../LogsCenterPanel', () => ({
  LogsCenterPanel: (props: Record<string, unknown>) => {
    panelCalls.logs(props);
    return <div data-testid={`panel-logs-${String(props.mode)}`}>LogsCenterPanel</div>;
  },
}));
vi.mock('../SystemSettingsPanel', () => ({
  SystemSettingsPanel: (props: Record<string, unknown>) => {
    panelCalls.settings(props);
    return <div data-testid="panel-settings">SystemSettingsPanel</div>;
  },
}));

function makeRouterProps(
  overrides: Partial<React.ComponentProps<typeof WorkspacePanelRouter>> = {}
): React.ComponentProps<typeof WorkspacePanelRouter> {
  return {
    activeTab: 'dashboard',
    config: makeConfig(),
    bootstrapError: null,
    bootstrapping: false,
    onRetryBootstrap: vi.fn(),
    accounts: [makeAccount()],
    pools: [makePool()],
    accountHealth: [],
    accountDriveRoles: [],
    drives: [makeDrive()],
    tasks: [makeTask()],
    presetTaskDraft: makeTask({ id: 'preset-task' }),
    presetDupDriveId: 'drv-preset',
    onNavigate: vi.fn(),
    onUnauthorized: vi.fn(),
    onSaveConfig: vi.fn().mockResolvedValue(undefined),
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
    ...overrides,
  };
}

describe('WorkspacePanelRouter', () => {
  beforeEach(() => {
    Object.values(panelCalls).forEach((fn) => fn.mockClear());
  });

  it('renders accessible ViewSkeleton when config is null without bootstrapError', async () => {
    const { container } = render(
      <WorkspacePanelRouter {...makeRouterProps({ config: null, bootstrapError: null })} />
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
          config: null,
          bootstrapError: '502 Bad Gateway',
          bootstrapping: false,
          onRetryBootstrap,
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
          config: null,
          bootstrapError: '502 Bad Gateway',
          bootstrapping: true,
          onRetryBootstrap,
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
          config: baseProps.config,
          drives: baseProps.drives,
          tasks: baseProps.tasks,
          onNavigate: baseProps.onNavigate,
          onRefreshAll: baseProps.onRefreshDashboard,
          onUnauthorized: baseProps.onUnauthorized,
          notify,
        },
      },
      {
        tab: 'accounts',
        testId: 'panel-accounts',
        spy: panelCalls.accounts,
        expectedProps: {
          config: baseProps.config,
          accounts: baseProps.accounts,
          pools: baseProps.pools,
          accountHealth: baseProps.accountHealth,
          accountDriveRoles: baseProps.accountDriveRoles,
          drives: baseProps.drives,
          onTriggerJobPoll: baseProps.onTriggerJobPoll,
          onSaveConfig: baseProps.onSaveConfig,
          onRefreshAll: baseProps.onRefreshAccounts,
          notify,
        },
      },
      {
        tab: 'drives',
        testId: 'panel-drives',
        spy: panelCalls.drives,
        expectedProps: {
          drives: baseProps.drives,
          accounts: baseProps.accounts,
          pools: baseProps.pools,
          accountDriveRoles: baseProps.accountDriveRoles,
          presetDupDriveId: baseProps.presetDupDriveId,
          onClearPresetDupDriveId: baseProps.onClearPresetDupDriveId,
          onRefreshAll: baseProps.onRefreshDrives,
          onTriggerJobPoll: baseProps.onTriggerJobPoll,
          onCreateTaskFromFolders: baseProps.onCreateTaskFromFolders,
          notify,
        },
      },
      {
        tab: 'files',
        testId: 'panel-files',
        spy: panelCalls.files,
        expectedProps: {
          tasks: baseProps.tasks,
          drives: baseProps.drives,
          onRefreshAll: baseProps.onRefreshFiles,
          notify,
        },
      },
      {
        tab: 'tasks',
        testId: 'panel-tasks',
        spy: panelCalls.tasks,
        expectedProps: {
          tasks: baseProps.tasks,
          drives: baseProps.drives,
          pools: baseProps.pools,
          accounts: baseProps.accounts,
          config: baseProps.config,
          presetDraft: baseProps.presetTaskDraft,
          onClearPresetDraft: baseProps.onClearPresetDraft,
          onOpenDriveDuplicates: baseProps.onOpenDriveDuplicates,
          onRefreshAll: baseProps.onRefreshTasks,
          onTriggerJobPoll: baseProps.onTriggerJobPoll,
          notify,
        },
      },
      {
        tab: 'workflows',
        testId: 'panel-workflows',
        spy: panelCalls.workflows,
        expectedProps: {
          config: baseProps.config,
          drives: baseProps.drives,
          tasks: baseProps.tasks,
          onTriggerJobPoll: baseProps.onTriggerJobPoll,
          notify,
        },
      },
      {
        tab: 'records',
        testId: 'panel-logs-records',
        spy: panelCalls.logs,
        expectedProps: {
          mode: 'records',
          notify,
        },
      },
      {
        tab: 'storage',
        testId: 'panel-storage',
        spy: panelCalls.storage,
        expectedProps: {
          config: baseProps.config,
          onSaveConfig: baseProps.onSaveConfig,
          notify,
        },
      },
      {
        tab: 'emby',
        testId: 'panel-emby',
        spy: panelCalls.emby,
        expectedProps: {
          config: baseProps.config,
          tasks: baseProps.tasks,
          onSaveConfig: baseProps.onSaveConfig,
          notify,
        },
      },
      {
        tab: 'notify',
        testId: 'panel-notify',
        spy: panelCalls.notify,
        expectedProps: {
          config: baseProps.config,
          onSaveConfig: baseProps.onSaveConfig,
          notify,
        },
      },
      {
        tab: 'settings',
        testId: 'panel-settings',
        spy: panelCalls.settings,
        expectedProps: {
          config: baseProps.config,
          onSaveConfig: baseProps.onSaveConfig,
          notify,
        },
      },
      {
        tab: 'logs',
        testId: 'panel-logs-logs',
        spy: panelCalls.logs,
        expectedProps: {
          mode: 'logs',
          notify,
        },
      },
    ];

    const { rerender } = render(<WorkspacePanelRouter {...baseProps} activeTab="dashboard" />);

    for (const c of cases) {
      c.spy.mockClear();
      rerender(<WorkspacePanelRouter {...baseProps} activeTab={c.tab} />);
      expect(await screen.findByTestId(c.testId)).toBeInTheDocument();
      expect(c.spy).toHaveBeenCalledTimes(1);
      expect(c.spy.mock.calls[0][0]).toEqual(c.expectedProps);
    }
  });
});
