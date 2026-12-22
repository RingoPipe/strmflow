import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { WorkflowRunRecord } from '../../types/workflows';
import { WorkflowRunsPanel } from './WorkflowRunsPanel';

const SAMPLE_RUNS: WorkflowRunRecord[] = [
  {
    id: 'run-1',
    workflow_id: 'wf-1',
    workflow_name: 'Nightly Pipeline',
    trigger_source: 'cron',
    status: 'success',
    started_at: '2026-01-02T03:00:00Z',
    duration_ms: 1200,
    summary: 'Synced 5 items',
    node_runs: [
      {
        node_id: 'n1',
        kind: 'trigger_cron',
        label: '定时触发',
        status: 'success',
        duration_ms: 10,
        summary: 'Fired at 03:00',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
      {
        node_id: 'n2',
        kind: 'task_sync',
        label: '同步任务',
        status: 'failed',
        duration_ms: 850,
        summary: 'Network timeout',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
      {
        node_id: 'n3',
        kind: 'notify_message',
        label: '推送通知',
        status: 'skipped',
        duration_ms: 0,
        summary: 'Condition false',
        strm_created: 0,
        strm_deleted: 0,
        changed_count: 0,
      },
    ],
  },
  {
    id: 'run-2',
    workflow_id: 'wf-1',
    workflow_name: 'Nightly Pipeline',
    trigger_source: 'manual',
    status: 'failed',
    started_at: '2026-01-01T03:00:00Z',
    duration_ms: 420,
    summary: 'Drive missing',
    node_runs: [],
  },
];

describe('WorkflowRunsPanel', () => {
  it('renders empty state when there are no runs', async () => {
    const { container } = render(
      <WorkflowRunsPanel runs={[]} activeRun={null} onSelectRun={vi.fn()} onSelectNode={vi.fn()} />
    );

    expect(screen.getByText('暂无运行记录')).toBeInTheDocument();
    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders run list and per-node execution details, wires selection callbacks, and passes axe audit', async () => {
    const user = userEvent.setup();
    const onSelectRun = vi.fn();
    const onSelectNode = vi.fn();

    const { container } = render(
      <WorkflowRunsPanel
        runs={SAMPLE_RUNS}
        activeRun={SAMPLE_RUNS[0]}
        onSelectRun={onSelectRun}
        onSelectNode={onSelectNode}
      />
    );

    expect(screen.getByText('Synced 5 items')).toBeInTheDocument();
    expect(screen.getByText('1200ms')).toBeInTheDocument();
    expect(screen.getByText('Drive missing')).toBeInTheDocument();
    expect(screen.getByText('逐节点执行明细')).toBeInTheDocument();

    expect(screen.getByText('success · 10ms')).toBeInTheDocument();
    expect(screen.getByText('failed · 850ms')).toBeInTheDocument();
    expect(screen.getByText('skipped · 0ms')).toBeInTheDocument();

    expect(screen.getByRole('group', { name: '工作流运行记录' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /cron/ })).toHaveAttribute('aria-pressed', 'true');
    const manualRunBtn = screen.getByRole('button', { name: /manual/ });
    expect(manualRunBtn).toHaveAttribute('aria-pressed', 'false');

    await user.click(manualRunBtn);
    expect(onSelectRun).toHaveBeenCalledWith('run-2');

    await user.click(screen.getByRole('button', { name: /同步任务/ }));
    expect(onSelectNode).toHaveBeenCalledWith('n2');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders SkeletonListRows while loading with no runs instead of empty state', async () => {
    const { container } = render(
      <WorkflowRunsPanel
        runs={[]}
        loading={true}
        activeRun={null}
        onSelectRun={vi.fn()}
        onSelectNode={vi.fn()}
      />
    );

    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-busy', 'true');
    expect(screen.queryByText('暂无运行记录')).not.toBeInTheDocument();
    expect(container.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders distinct status indicators for running, interrupted, and cancelled runs and passes axe audit', async () => {
    const statusRuns: WorkflowRunRecord[] = [
      {
        id: 'run-running',
        workflow_id: 'wf-1',
        workflow_name: 'Pipeline',
        trigger_source: 'ManualRun',
        status: 'running',
        started_at: '2026-01-03T03:00:00Z',
        duration_ms: 0,
        summary: '工作流执行中（已记录节点：成功 1 / 失败 0 / 跳过 0）',
        node_runs: [],
      },
      {
        id: 'run-interrupted',
        workflow_id: 'wf-1',
        workflow_name: 'Pipeline',
        trigger_source: 'Cron',
        status: 'interrupted',
        started_at: '2026-01-02T03:00:00Z',
        duration_ms: 850,
        summary: '服务重启中断（已记录节点：成功 1 / 失败 0 / 跳过 0）',
        node_runs: [],
      },
      {
        id: 'run-cancelled',
        workflow_id: 'wf-1',
        workflow_name: 'Pipeline',
        trigger_source: 'Webhook',
        status: 'cancelled',
        started_at: '2026-01-01T03:00:00Z',
        duration_ms: 120,
        summary: '已取消',
        node_runs: [],
      },
    ];

    const { container } = render(
      <WorkflowRunsPanel
        runs={statusRuns}
        activeRun={statusRuns[0]}
        onSelectRun={vi.fn()}
        onSelectNode={vi.fn()}
      />
    );

    expect(screen.getByRole('img', { name: '运行中' })).toBeInTheDocument();
    expect(screen.getByText('运行中')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: '运行中断' })).toBeInTheDocument();
    expect(screen.getByText('850ms')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: '已取消' })).toBeInTheDocument();
    expect(screen.getByText('120ms')).toBeInTheDocument();
    expect(screen.queryByRole('img', { name: '运行失败' })).not.toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
