import { Profiler } from 'react';
import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const renderCounts = vi.hoisted(() => ({
  workflows: 0,
  logs: 0,
  fileManager: 0,
  filePanes: { left: 0, right: 0 } as Record<string, number>,
}));

vi.mock('./components/workflows', () => ({
  WorkflowsPanel: function MockWorkflowsPanel() {
    renderCounts.workflows += 1;
    return <div data-testid="mock-workflows-panel">Workflows Mock</div>;
  },
}));

vi.mock('./components/LogsCenterPanel', () => ({
  LogsCenterPanel: function MockLogsCenterPanel({ mode }: { mode: string }) {
    renderCounts.logs += 1;
    return <div data-testid="mock-logs-panel">Logs Mock ({mode})</div>;
  },
}));

vi.mock('./components/FileManagerPanel', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./components/FileManagerPanel')>();
  const { Profiler } = await import('react');
  const RealFileManagerPanel = actual.FileManagerPanel;
  return {
    FileManagerPanel: function TrackedFileManagerPanel(
      props: React.ComponentProps<typeof RealFileManagerPanel>
    ) {
      return (
        <Profiler
          id="file-manager-panel"
          onRender={() => {
            renderCounts.fileManager += 1;
          }}
        >
          <RealFileManagerPanel {...props} />
        </Profiler>
      );
    },
  };
});

vi.mock('./components/file-manager/FilePaneView', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./components/file-manager/FilePaneView')>();
  const { Profiler } = await import('react');
  const RealFilePaneView = actual.FilePaneView;
  return {
    FilePaneView: function TrackedFilePaneView(
      props: React.ComponentProps<typeof RealFilePaneView>
    ) {
      return (
        <Profiler
          id={`file-pane-${props.paneId}`}
          onRender={() => {
            renderCounts.filePanes[props.paneId] = (renderCounts.filePanes[props.paneId] ?? 0) + 1;
          }}
        >
          <RealFilePaneView {...props} />
        </Profiler>
      );
    },
  };
});

import { App } from './App';
import { HeaderStatusMetrics } from './components/shell/AppHeader';
import { SidebarIndexedNodes } from './components/shell/AppNavigation';
import { ConfirmProvider } from './components/UiPrimitives';
import { setActiveJobsSnapshot } from './stores/activeJobsStore';
import { setOverviewSnapshot } from './stores/overviewStore';
import { dismissToast, notify } from './stores/toastStore';
import type { ActiveJob } from './types';
import {
  installFetchRouter,
  makeAccount,
  makeConfig,
  makeDrive,
  makeFmEntry,
  makeMedium,
  makeOverview,
  makeTask,
} from './test/fixtures';

function buildRoutes() {
  return {
    'GET /api/overview': () => makeOverview({ total_indexed_nodes: 1000, uptime_display: '1h' }),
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
      latest_items: [],
      generated_at: '2026-01-01T00:00:00Z',
    }),
  };
}

function makeRunningJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-iso-1',
    kind: 'task_sync',
    target_id: 'task-1',
    target_name: 'Movies Sync',
    action_label: '增量同步',
    phase: '扫描目录',
    processed: 10,
    total: 100,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 3,
    ...overrides,
  };
}

describe('App render isolation for overview, active jobs, and toast stores', () => {
  beforeEach(() => {
    renderCounts.workflows = 0;
    renderCounts.logs = 0;
    renderCounts.fileManager = 0;
    renderCounts.filePanes = { left: 0, right: 0 };
  });

  afterEach(() => {
    window.history.replaceState({}, '', '/');
  });

  it('does not re-render WorkflowsPanel on overview, active job, or toast store updates', async () => {
    window.history.replaceState({}, '', '/workflows');
    installFetchRouter(buildRoutes());

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByTestId('mock-workflows-panel')).toBeInTheDocument();
    // Wait for initial jobs poll triggered on mount to settle
    await waitFor(() => {
      expect(screen.getByText(/已索引 1,000 节点/)).toBeInTheDocument();
    });

    const baselineRenders = renderCounts.workflows;
    expect(baselineRenders).toBeGreaterThan(0);

    // 1. Overview snapshot update refreshes leaf sidebar/header widgets without re-rendering WorkflowsPanel
    act(() => {
      setOverviewSnapshot(
        makeOverview({ total_indexed_nodes: 2500, uptime_display: '2h 15m', enabled_tasks: 1 })
      );
    });
    expect(screen.getByText(/已索引 2,500 节点/)).toBeInTheDocument();
    expect(screen.getByText('2h 15m')).toBeInTheDocument();
    expect(renderCounts.workflows).toBe(baselineRenders);

    // 2. Active job start and progress ticks update ActiveJobsBanner without re-rendering WorkflowsPanel
    act(() => {
      setActiveJobsSnapshot([makeRunningJob({ processed: 20, phase: '生成 STRM' })]);
    });
    expect(screen.getByRole('region', { name: '后台运行任务' })).toBeInTheDocument();
    expect(screen.getByText('生成 STRM')).toBeInTheDocument();
    expect(renderCounts.workflows).toBe(baselineRenders);

    act(() => {
      setActiveJobsSnapshot([makeRunningJob({ processed: 65, phase: '刷新 Emby' })]);
    });
    expect(screen.getByText('刷新 Emby')).toBeInTheDocument();
    expect(renderCounts.workflows).toBe(baselineRenders);

    // 3. Toast notify and dismiss update ToastViewport without re-rendering WorkflowsPanel
    let toastId = 0;
    act(() => {
      toastId = notify('success', '工作流已保存');
    });
    expect(screen.getByText('工作流已保存')).toBeInTheDocument();
    expect(renderCounts.workflows).toBe(baselineRenders);

    act(() => {
      dismissToast(toastId);
    });
    expect(renderCounts.workflows).toBe(baselineRenders);
  });

  it('does not re-render LogsCenterPanel on overview, active job, or toast store updates', async () => {
    window.history.replaceState({}, '', '/logs');
    installFetchRouter(buildRoutes());

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByTestId('mock-logs-panel')).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByText(/已索引 1,000 节点/)).toBeInTheDocument();
    });

    const baselineRenders = renderCounts.logs;
    expect(baselineRenders).toBeGreaterThan(0);

    act(() => {
      setOverviewSnapshot(makeOverview({ total_indexed_nodes: 4200, uptime_display: '3h' }));
      setActiveJobsSnapshot([makeRunningJob({ processed: 50, phase: '拉取变更' })]);
      notify('error', '模拟告警提示');
    });

    expect(screen.getByText(/已索引 4,200 节点/)).toBeInTheDocument();
    expect(screen.getByText('拉取变更')).toBeInTheDocument();
    expect(screen.getByText('模拟告警提示')).toBeInTheDocument();
    expect(renderCounts.logs).toBe(baselineRenders);
  });

  it('does not re-render FileManagerPanel or dual-pane FilePaneView on overview polling updates or unrelated App re-renders', async () => {
    const user = userEvent.setup();
    window.history.replaceState({}, '', '/files');

    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });
    const gdMedium = makeMedium({
      id: 'gdrive:drv-1',
      medium: 'gdrive',
      group: 'gdrive',
      drive_id: 'drv-1',
      label: 'Media Drive',
      subtitle: 'Media Drive',
      root_path: '/',
    });

    installFetchRouter({
      ...buildRoutes(),
      'GET /api/fm/media': () => [gdMedium, localMedium],
      'GET /api/fm/list': (req) => ({
        medium: req.url.includes('medium=gdrive') ? 'gdrive' : 'local',
        drive_id: req.url.includes('medium=gdrive') ? 'drv-1' : '',
        current_path: req.url.includes('medium=gdrive') ? '/' : '/data/strm',
        current_id: req.url.includes('medium=gdrive') ? 'drv-1' : '/data/strm',
        source: req.url.includes('medium=gdrive') ? 'tree' : 'local',
        read_only: false,
        breadcrumbs: [{ name: 'Root', path: '/', id: 'root' }],
        entries: [makeFmEntry({ id: 'e1', name: 'Interstellar.mkv', path: '/Interstellar.mkv' })],
      }),
    });

    render(
      <ConfirmProvider>
        <App />
      </ConfirmProvider>
    );

    expect(await screen.findByText('Interstellar.mkv')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /双栏分屏/ }));
    await waitFor(() => {
      expect(screen.getAllByText('Interstellar.mkv')).toHaveLength(2);
    });

    const baselinePanel = renderCounts.fileManager;
    const baselineLeft = renderCounts.filePanes.left;
    const baselineRight = renderCounts.filePanes.right;
    expect(baselinePanel).toBeGreaterThan(0);
    expect(baselineLeft).toBeGreaterThan(0);
    expect(baselineRight).toBeGreaterThan(0);

    // 1. Identical overview poll snapshot -> zero re-renders
    act(() => {
      setOverviewSnapshot(makeOverview({ total_indexed_nodes: 1000, uptime_display: '1h' }));
    });
    expect(renderCounts.fileManager).toBe(baselinePanel);
    expect(renderCounts.filePanes.left).toBe(baselineLeft);
    expect(renderCounts.filePanes.right).toBe(baselineRight);

    // 2. Updated overview poll snapshot -> zero re-renders of FileManagerPanel or either FilePaneView
    act(() => {
      setOverviewSnapshot(makeOverview({ total_indexed_nodes: 9876, uptime_display: '4h 12m' }));
    });
    expect(screen.getByText(/已索引 9,876 节点/)).toBeInTheDocument();
    expect(renderCounts.fileManager).toBe(baselinePanel);
    expect(renderCounts.filePanes.left).toBe(baselineLeft);
    expect(renderCounts.filePanes.right).toBe(baselineRight);

    // 3. Unrelated App state change (dark mode toggle) -> zero re-renders of FileManagerPanel or panes
    await user.click(screen.getByRole('button', { name: /切换深色主题|切换浅色主题/ }));
    expect(renderCounts.fileManager).toBe(baselinePanel);
    expect(renderCounts.filePanes.left).toBe(baselineLeft);
    expect(renderCounts.filePanes.right).toBe(baselineRight);
  });

  it('isolates SidebarIndexedNodes and HeaderStatusMetrics across idle polls and uptime_display ticks', () => {
    let sidebarCommits = 0;
    let headerCommits = 0;

    act(() => {
      setOverviewSnapshot(
        makeOverview({
          total_indexed_nodes: 1500,
          enabled_tasks: 2,
          uptime_seconds: 300,
          uptime_display: '5m 0s',
          active_watches: 1,
        })
      );
    });

    render(
      <>
        <Profiler
          id="sidebar-indexed-nodes"
          onRender={() => {
            sidebarCommits += 1;
          }}
        >
          <SidebarIndexedNodes />
        </Profiler>
        <Profiler
          id="header-status-metrics"
          onRender={() => {
            headerCommits += 1;
          }}
        >
          <HeaderStatusMetrics driveCount={2} taskCount={4} />
        </Profiler>
      </>
    );

    expect(screen.getByText(/已索引 1,500 节点/)).toBeInTheDocument();
    expect(screen.getByText('5m 0s')).toBeInTheDocument();
    const sidebarBaseline = sidebarCommits;
    const headerBaseline = headerCommits;

    // 10 idle polls incrementing only uptime_seconds produce 0 commits in both widgets
    for (let i = 1; i <= 10; i += 1) {
      act(() => {
        setOverviewSnapshot(
          makeOverview({
            total_indexed_nodes: 1500,
            enabled_tasks: 2,
            uptime_seconds: 300 + i * 8,
            uptime_display: '5m 0s',
            active_watches: 1,
          })
        );
      });
    }

    expect(sidebarCommits).toBe(sidebarBaseline);
    expect(headerCommits).toBe(headerBaseline);

    // 5 uptime_display ticks update HeaderStatusMetrics while SidebarIndexedNodes stays idle
    for (let i = 1; i <= 5; i += 1) {
      act(() => {
        setOverviewSnapshot(
          makeOverview({
            total_indexed_nodes: 1500,
            enabled_tasks: 2,
            uptime_seconds: 380 + i * 8,
            uptime_display: `5m ${i * 8}s`,
            active_watches: 1,
          })
        );
      });
    }

    expect(screen.getByText('5m 40s')).toBeInTheDocument();
    expect(headerCommits).toBe(headerBaseline + 5);
    expect(sidebarCommits).toBe(sidebarBaseline);

    // Unrelated active_watches updates keep both shell widgets idle
    act(() => {
      setOverviewSnapshot(
        makeOverview({
          total_indexed_nodes: 1500,
          enabled_tasks: 2,
          uptime_seconds: 428,
          uptime_display: '5m 40s',
          active_watches: 4,
        })
      );
    });

    expect(headerCommits).toBe(headerBaseline + 5);
    expect(sidebarCommits).toBe(sidebarBaseline);
  });
});
