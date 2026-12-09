import { act, render, screen, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const renderCounts = vi.hoisted(() => ({
  workflows: 0,
  logs: 0,
}));

vi.mock('./components/WorkflowsPanel', () => ({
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

import { App } from './App';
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
});
