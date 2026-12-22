import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../types/common';
import { MODAL_EXIT_DURATION_MS } from '../../hooks/useAnimatedPresence';
import { makeDrive } from '../../test/fixtures';
import { DriveActiveJobsBanner } from './DriveActiveJobsBanner';

function makeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'tree_pull',
    target_id: 'drv-1',
    target_name: 'Movies Drive',
    action_label: '全量拉取目录树',
    phase: '拉取目录节点中',
    processed: 500,
    total: 1000,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 10,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

describe('DriveActiveJobsBanner', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('returns null when there are no active or pending drive jobs', () => {
    const { container } = render(
      <DriveActiveJobsBanner
        drives={[makeDrive()]}
        driveActiveJobs={[]}
        driveJobById={new Map()}
        pendingJobs={{}}
        jobsFetchedAt={Date.now()}
        controlDriveJob={vi.fn().mockResolvedValue(undefined)}
      />
    );

    expect(container).toBeEmptyDOMElement();
  });

  it('renders running, paused, cancelling, and pending jobs with deduplicated counts and controls', async () => {
    const user = userEvent.setup();
    const controlDriveJob = vi.fn().mockResolvedValue(undefined);
    const now = Date.now();

    const runningJob = makeJob({
      id: 'job-run',
      target_id: 'drv-1',
      target_name: 'Movies Drive',
      phase: '写入 SQLite 快照',
      processed: 995,
      total: 1000,
      state: 'running',
    });
    const pausedJob = makeJob({
      id: 'job-paused',
      target_id: 'drv-2',
      target_name: 'TV Drive',
      phase: '等待恢复',
      processed: 20,
      total: 1000,
      state: 'paused',
      can_pause: true,
      can_cancel: false,
    });
    const cancellingJob = makeJob({
      id: 'job-cancelling',
      target_id: 'drv-3',
      target_name: 'Anime Drive',
      phase: '正在停止',
      processed: 40,
      total: 0,
      state: 'cancelling',
    });

    const driveJobById = new Map<string, ActiveJob>([
      ['drv-1', runningJob],
      ['drv-2', pausedJob],
      ['drv-3', cancellingJob],
    ]);

    const { container } = render(
      <DriveActiveJobsBanner
        drives={[
          makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' }),
          makeDrive({ drive_id: 'drv-4', drive_name: 'Docs Drive' }),
        ]}
        driveActiveJobs={[runningJob, pausedJob, cancellingJob]}
        driveJobById={driveJobById}
        pendingJobs={{
          // drv-1 overlaps with active job and should not render duplicate pending card
          'drv-1': { label: '全量拉取目录树', startedAt: now },
          'drv-4': { label: '增量同步', startedAt: now },
          'drv-unknown': { label: '全量拉取目录树', startedAt: now },
        }}
        jobsFetchedAt={now}
        controlDriveJob={controlDriveJob}
      />
    );

    // 5 unique target IDs: drv-1, drv-2, drv-3, drv-4, drv-unknown
    expect(screen.getByText(/网盘同步进行中（5 个活跃任务）/)).toBeInTheDocument();

    // SQLite phase clamps to 99%; paused job shows "已暂停 · phase" and ~2%
    expect(screen.getByText('~99%')).toBeInTheDocument();
    expect(screen.getByText('995 / 预估 1,000')).toBeInTheDocument();
    expect(screen.getByText('已暂停 · 等待恢复')).toBeInTheDocument();
    expect(screen.getByText('~2%')).toBeInTheDocument();
    expect(screen.getByText('停止中')).toBeInTheDocument();

    // Pending cards rendered only for non-active drives, falling back to drive_id
    expect(screen.getByText('Docs Drive')).toBeInTheDocument();
    expect(screen.getByText('增量同步')).toBeInTheDocument();
    expect(screen.getByText('drv-unknown')).toBeInTheDocument();
    expect(screen.getAllByText('启动中...')).toHaveLength(2);

    // Trigger pause, cancel, and resume
    await user.click(screen.getByRole('button', { name: /暂停/ }));
    expect(controlDriveJob).toHaveBeenCalledWith(runningJob, 'pause');

    await user.click(screen.getByRole('button', { name: /停止/ }));
    expect(controlDriveJob).toHaveBeenCalledWith(runningJob, 'cancel');

    await user.click(screen.getByRole('button', { name: /继续/ }));
    expect(controlDriveJob).toHaveBeenCalledWith(pausedJob, 'resume');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('clamps non-SQLite progress percentage at 98%', () => {
    const job = makeJob({
      processed: 1500,
      total: 1000,
      phase: '拉取目录节点中',
    });

    render(
      <DriveActiveJobsBanner
        drives={[makeDrive()]}
        driveActiveJobs={[job]}
        driveJobById={new Map([[job.target_id, job]])}
        pendingJobs={{}}
        jobsFetchedAt={Date.now()}
        controlDriveJob={vi.fn().mockResolvedValue(undefined)}
      />
    );

    expect(screen.getByText('~98%')).toBeInTheDocument();
  });

  it('retains last visible drive job snapshot while exiting, disables controls, and unmounts on animationEnd or fallback timer', () => {
    vi.useFakeTimers();
    const controlDriveJob = vi.fn().mockResolvedValue(undefined);
    const job = makeJob({ id: 'job-exit', target_id: 'drv-1', target_name: 'Movies Drive' });
    const now = Date.now();

    const { container, rerender } = render(
      <DriveActiveJobsBanner
        drives={[makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' })]}
        driveActiveJobs={[job]}
        driveJobById={new Map([[job.target_id, job]])}
        pendingJobs={{}}
        jobsFetchedAt={now}
        controlDriveJob={controlDriveJob}
      />
    );

    const openBanner = screen.getByRole('region', { name: '网盘同步进行中' });
    expect(openBanner).toHaveAttribute('data-state', 'open');

    rerender(
      <DriveActiveJobsBanner
        drives={[makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' })]}
        driveActiveJobs={[]}
        driveJobById={new Map()}
        pendingJobs={{}}
        jobsFetchedAt={now}
        controlDriveJob={controlDriveJob}
      />
    );

    const closingBanner = container.querySelector('[data-state="closed"]') as HTMLElement | null;
    expect(closingBanner).not.toBeNull();
    expect(closingBanner).toHaveAttribute('aria-hidden', 'true');
    expect(closingBanner?.className).toContain('pointer-events-none');
    expect(closingBanner).toHaveTextContent('Movies Drive');
    expect(closingBanner).toHaveTextContent('网盘同步进行中（1 个活跃任务）');
    expect(screen.getByRole('button', { name: /暂停/, hidden: true })).toBeDisabled();
    expect(screen.getByRole('button', { name: /停止/, hidden: true })).toBeDisabled();

    fireEvent.animationEnd(closingBanner!);
    expect(container).toBeEmptyDOMElement();

    rerender(
      <DriveActiveJobsBanner
        drives={[makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' })]}
        driveActiveJobs={[job]}
        driveJobById={new Map([[job.target_id, job]])}
        pendingJobs={{}}
        jobsFetchedAt={now}
        controlDriveJob={controlDriveJob}
      />
    );
    rerender(
      <DriveActiveJobsBanner
        drives={[makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' })]}
        driveActiveJobs={[]}
        driveJobById={new Map()}
        pendingJobs={{}}
        jobsFetchedAt={now}
        controlDriveJob={controlDriveJob}
      />
    );
    expect(container.querySelector('[data-state="closed"]')).toHaveTextContent('Movies Drive');

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS);
    });
    expect(container).toBeEmptyDOMElement();
  });

  it('unmounts immediately when prefers-reduced-motion: reduce matches', () => {
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockReturnValue({
      matches: true,
      media: '(prefers-reduced-motion: reduce)',
      onchange: null,
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      addListener: vi.fn(),
      removeListener: vi.fn(),
      dispatchEvent: vi.fn(),
    });

    try {
      const job = makeJob({ id: 'job-rm', target_id: 'drv-1', target_name: 'Movies Drive' });
      const { container, rerender } = render(
        <DriveActiveJobsBanner
          drives={[makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' })]}
          driveActiveJobs={[job]}
          driveJobById={new Map([[job.target_id, job]])}
          pendingJobs={{}}
          jobsFetchedAt={Date.now()}
          controlDriveJob={vi.fn().mockResolvedValue(undefined)}
        />
      );
      expect(screen.getByRole('region', { name: '网盘同步进行中' })).toBeInTheDocument();

      rerender(
        <DriveActiveJobsBanner
          drives={[makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' })]}
          driveActiveJobs={[]}
          driveJobById={new Map()}
          pendingJobs={{}}
          jobsFetchedAt={Date.now()}
          controlDriveJob={vi.fn().mockResolvedValue(undefined)}
        />
      );
      expect(container).toBeEmptyDOMElement();
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });
});
