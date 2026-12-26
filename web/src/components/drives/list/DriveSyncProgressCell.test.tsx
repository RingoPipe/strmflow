import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import type { ActiveJob } from '../../../types/common';
import { DriveSyncProgressCell } from './DriveSyncProgressCell';

function makeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'tree_pull',
    target_id: 'drv-1',
    target_name: 'Movies Drive',
    action_label: '全量拉取目录树',
    phase: '拉取目录节点中',
    processed: 250,
    total: 1000,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 15,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

function renderCell(props: React.ComponentProps<typeof DriveSyncProgressCell>) {
  return render(
    <table>
      <tbody>
        <tr>
          <DriveSyncProgressCell {...props} />
        </tr>
      </tbody>
    </table>
  );
}

describe('DriveSyncProgressCell', () => {
  it('renders formatted totalNodes when idle', () => {
    renderCell({
      totalNodes: 123456,
      progress: { hasTotal: false, percent: null },
      jobsFetchedAt: Date.now(),
    });

    expect(screen.getByText('123,456')).toBeInTheDocument();
  });

  it('renders pending startup indicator when pendingJob is set without activeJob', () => {
    renderCell({
      totalNodes: 100,
      pendingJob: { label: '增量同步', startedAt: Date.now() },
      progress: { hasTotal: false, percent: null },
      jobsFetchedAt: Date.now(),
    });

    const status = screen.getByRole('status');
    expect(status).toHaveAttribute('aria-live', 'polite');
    expect(status).toHaveTextContent('正在启动增量同步...');
  });

  it('renders active job with determinate progress bar, total estimate, clock, and phase title', () => {
    const now = Date.now();
    const { container } = renderCell({
      totalNodes: 100,
      activeJob: makeJob({ processed: 250, total: 1000, phase: '分页遍历中', elapsed_seconds: 15 }),
      progress: { hasTotal: true, percent: 25 },
      jobsFetchedAt: now,
    });

    expect(screen.getByText('250')).toBeInTheDocument();
    expect(screen.getByText('/ ~1,000')).toBeInTheDocument();
    expect(screen.getByText('00:15')).toBeInTheDocument();
    const phase = screen.getByText('分页遍历中');
    expect(phase).toHaveAttribute('title', '分页遍历中');

    const progressbar = screen.getByRole('progressbar', { name: '全量拉取目录树' });
    expect(progressbar).toHaveAttribute('aria-valuemin', '0');
    expect(progressbar).toHaveAttribute('aria-valuemax', '100');
    expect(progressbar).toHaveAttribute('aria-valuenow', '25');
    expect(progressbar).toHaveAttribute('aria-valuetext', '25% - 分页遍历中');

    const progressBar = container.querySelector('[style*="width: 25%"]');
    expect(progressBar).toBeInTheDocument();
  });

  it('enforces 4% minimum bar width for tiny percentages and renders indeterminate bar when percent is null', () => {
    const now = Date.now();
    const { container, unmount } = renderCell({
      totalNodes: 100,
      activeJob: makeJob({ processed: 1, total: 1000 }),
      progress: { hasTotal: true, percent: 1 },
      jobsFetchedAt: now,
    });

    expect(container.querySelector('[style*="width: 4%"]')).toBeInTheDocument();
    unmount();

    const indeterminate = renderCell({
      totalNodes: 100,
      activeJob: makeJob({ processed: 42, total: 0 }),
      progress: { hasTotal: false, percent: null },
      jobsFetchedAt: now,
    });

    expect(screen.getByText('42')).toBeInTheDocument();
    expect(screen.queryByText(/\/ ~/)).not.toBeInTheDocument();
    const indeterminateBar = screen.getByRole('progressbar', { name: '全量拉取目录树' });
    expect(indeterminateBar).not.toHaveAttribute('aria-valuenow');
    expect(indeterminateBar).toHaveAttribute('aria-valuetext', '拉取目录节点中');
    expect(indeterminate.container.querySelector('.animate-pulse')).toBeInTheDocument();
    indeterminate.unmount();

    const fallbackPaused = renderCell({
      totalNodes: 100,
      activeJob: makeJob({
        action_label: '',
        phase: '',
        processed: 10,
        total: 0,
        state: 'paused',
      }),
      progress: { hasTotal: false, percent: null },
      jobsFetchedAt: now,
    });

    const fallbackBar = screen.getByRole('progressbar', { name: '同步进度' });
    expect(fallbackBar).not.toHaveAttribute('aria-valuetext');
    expect(fallbackPaused.container.querySelector('.bg-indicator-warn')).toBeInTheDocument();
  });
});
