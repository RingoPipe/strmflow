import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../types/common';
import { MODAL_EXIT_DURATION_MS } from '../../hooks/useAnimatedPresence';
import { setActiveJobsSnapshot } from '../../stores/activeJobsStore';
import { registerJobPollTrigger } from '../../stores/appDomainsStore';
import { installFetchRouter, jsonResponse } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { ActiveJobsBanner, JobStatusAnnouncer } from './ActiveJobsBanner';
import { ToastViewport } from './ToastViewport';

function makeActiveJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'sync',
    target_id: 'task-1',
    target_name: 'Movies Sync',
    action_label: '全量同步',
    phase: '扫描目录中',
    processed: 25,
    total: 100,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 12,
    ...overrides,
  };
}

describe('ActiveJobsBanner and JobStatusAnnouncer', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('renders nothing when there are no active jobs while keeping JobStatusAnnouncer mounted', () => {
    render(
      <ConfirmProvider>
        <JobStatusAnnouncer />
        <ActiveJobsBanner />
      </ConfirmProvider>
    );

    expect(screen.queryByRole('region', { name: '后台运行任务' })).not.toBeInTheDocument();

    const announcer = screen.getByTestId('job-status-announcer');
    expect(announcer).toHaveAttribute('role', 'status');
    expect(announcer).toHaveAttribute('aria-live', 'polite');
    expect(announcer).toHaveAttribute('aria-atomic', 'true');
    expect(announcer).toHaveTextContent('');
  });

  it('renders running, paused, and cancelling jobs with appropriate badges, buttons, and zero axe violations', async () => {
    setActiveJobsSnapshot([
      makeActiveJob({
        id: 'job-run',
        target_name: 'Movies Sync',
        action_label: '增量同步',
        phase: '比对差异',
        state: 'running',
        can_pause: true,
        can_cancel: true,
        elapsed_seconds: 8,
      }),
      makeActiveJob({
        id: 'job-paused',
        target_name: 'TV Sync',
        action_label: '全量同步',
        phase: '等待恢复',
        state: 'paused',
        can_pause: true,
        can_cancel: false,
        elapsed_seconds: 30,
      }),
      makeActiveJob({
        id: 'job-cancelling',
        target_name: 'Anime Sync',
        action_label: '全量同步',
        phase: '正在收尾',
        state: 'cancelling',
        can_pause: true,
        can_cancel: true,
        elapsed_seconds: 45,
      }),
    ]);

    const { container } = render(
      <ConfirmProvider>
        <JobStatusAnnouncer />
        <ActiveJobsBanner />
      </ConfirmProvider>
    );

    const region = screen.getByRole('region', { name: '后台运行任务' });
    expect(within(region).getByText('Movies Sync')).toBeInTheDocument();
    expect(within(region).getByText('增量同步')).toBeInTheDocument();
    expect(within(region).getByText('比对差异')).toBeInTheDocument();

    expect(within(region).getByText('TV Sync')).toBeInTheDocument();
    expect(within(region).getByText('已暂停')).toBeInTheDocument();
    expect(within(region).getByText('等待恢复')).toBeInTheDocument();

    expect(within(region).getByText('Anime Sync')).toBeInTheDocument();
    expect(within(region).getByText('停止中')).toBeInTheDocument();

    // Only running job has Pause + Cancel; paused job has Resume only; cancelling job hides controls
    expect(within(region).getAllByRole('button', { name: /暂停/ })).toHaveLength(1);
    expect(within(region).getAllByRole('button', { name: /继续/ })).toHaveLength(1);
    expect(within(region).getAllByRole('button', { name: /停止/ })).toHaveLength(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('handles pause, resume, and error feedback via API and triggers polling', async () => {
    const user = userEvent.setup();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);
    let failResume = false;

    const calls = installFetchRouter({
      'POST /api/jobs/job-1/pause': () => ({ ok: true }),
      'POST /api/jobs/job-1/resume': () =>
        failResume ? jsonResponse({ error: '任务无法恢复' }, 500) : { ok: true },
    });

    setActiveJobsSnapshot([makeActiveJob({ id: 'job-1', state: 'running' })]);

    render(
      <ConfirmProvider>
        <ToastViewport />
        <ActiveJobsBanner />
      </ConfirmProvider>
    );

    await user.click(screen.getByRole('button', { name: /暂停/ }));
    await waitFor(() => {
      expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);
    });
    expect(calls[0]).toMatchObject({ method: 'POST', url: '/api/jobs/job-1/pause' });
    expect(screen.getByTestId('toast-status-region')).toHaveTextContent('已暂停「Movies Sync」');

    // Switch store snapshot to paused and test resume error
    act(() => {
      setActiveJobsSnapshot([makeActiveJob({ id: 'job-1', state: 'paused', phase: '已暂停' })]);
    });
    failResume = true;
    await user.click(screen.getByRole('button', { name: /继续/ }));
    await waitFor(() => {
      expect(screen.getByTestId('toast-alert-region')).toHaveTextContent('任务无法恢复');
    });
    expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);

    // Retry resume successfully
    failResume = false;
    await user.click(screen.getByRole('button', { name: /继续/ }));
    await waitFor(() => {
      expect(onTriggerJobPoll).toHaveBeenCalledTimes(2);
    });
    expect(screen.getByTestId('toast-status-region')).toHaveTextContent('已继续「Movies Sync」');
  });

  it('confirms before cancelling a job and aborts cancellation when declined', async () => {
    const user = userEvent.setup();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    const calls = installFetchRouter({
      'POST /api/jobs/job-1/cancel': () => ({ ok: true }),
    });

    setActiveJobsSnapshot([makeActiveJob({ id: 'job-1', target_name: 'Movies Sync' })]);

    render(
      <ConfirmProvider>
        <ToastViewport />
        <ActiveJobsBanner />
      </ConfirmProvider>
    );

    // Decline confirmation -> no cancel API call
    await user.click(screen.getByRole('button', { name: /停止/ }));
    expect(await screen.findByText('停止后台任务')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await waitFor(() => {
      expect(screen.queryByText('停止后台任务')).not.toBeInTheDocument();
    });
    expect(calls).toHaveLength(0);
    expect(onTriggerJobPoll).not.toHaveBeenCalled();

    // Confirm cancellation -> calls cancel endpoint and notifies user
    await user.click(screen.getByRole('button', { name: /停止/ }));
    await user.click(await screen.findByRole('button', { name: '确认停止' }));

    await waitFor(() => {
      expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);
    });
    expect(calls).toHaveLength(1);
    expect(calls[0]).toMatchObject({ method: 'POST', url: '/api/jobs/job-1/cancel' });
    expect(screen.getByTestId('toast-status-region')).toHaveTextContent(
      '正在安全停止「Movies Sync」...'
    );
  });

  it('announces job lifecycle transitions and increments elapsed seconds only for running jobs', () => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-01-01T00:00:12Z'));

    setActiveJobsSnapshot([makeActiveJob({ id: 'job-1', state: 'running', elapsed_seconds: 12 })]);

    render(
      <ConfirmProvider>
        <JobStatusAnnouncer />
        <ActiveJobsBanner />
      </ConfirmProvider>
    );

    const announcer = screen.getByTestId('job-status-announcer');
    expect(announcer).toHaveTextContent('后台任务「Movies Sync」全量同步已开始');
    expect(screen.getByText('12s')).toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(3000);
    });
    expect(screen.getByText('15s')).toBeInTheDocument();
    expect(announcer.textContent).not.toMatch(/\d+s/);

    // Transition to paused freezes elapsed timer and announces pause
    act(() => {
      setActiveJobsSnapshot([makeActiveJob({ id: 'job-1', state: 'paused', elapsed_seconds: 15 })]);
    });
    expect(announcer).toHaveTextContent('后台任务「Movies Sync」已暂停');

    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(screen.getByText('15s')).toBeInTheDocument();

    // Transition to completed announces completion, retains snapshot while exiting, and unmounts after exit timer
    act(() => {
      setActiveJobsSnapshot([]);
    });
    expect(announcer).toHaveTextContent('后台任务「Movies Sync」全量同步已完成');
    expect(screen.queryByRole('region', { name: '后台运行任务' })).not.toBeInTheDocument();
    const exitingSection = document.querySelector('section[data-state="closed"]');
    expect(exitingSection).not.toBeNull();
    expect(exitingSection).toHaveTextContent('Movies Sync');
    expect(exitingSection).toHaveAttribute('aria-hidden', 'true');
    expect(exitingSection?.className).toContain('pointer-events-none');

    act(() => {
      vi.advanceTimersByTime(MODAL_EXIT_DURATION_MS);
    });
    expect(document.querySelector('section[data-state]')).toBeNull();
  });

  it('unmounts on animationEnd during exit and immediately under prefers-reduced-motion: reduce', () => {
    setActiveJobsSnapshot([makeActiveJob({ id: 'job-exit', target_name: 'Series Sync' })]);

    const { container } = render(
      <ConfirmProvider>
        <ActiveJobsBanner />
      </ConfirmProvider>
    );

    expect(screen.getByRole('region', { name: '后台运行任务' })).toHaveAttribute(
      'data-state',
      'open'
    );

    act(() => {
      setActiveJobsSnapshot([]);
    });

    const closingSection = container.querySelector('section[data-state="closed"]');
    expect(closingSection).not.toBeNull();
    expect(closingSection).toHaveTextContent('Series Sync');
    expect(screen.getByRole('button', { name: /暂停/, hidden: true })).toBeDisabled();
    expect(screen.getByRole('button', { name: /停止/, hidden: true })).toBeDisabled();

    fireEvent.animationEnd(closingSection!);
    expect(container.querySelector('section[data-state]')).toBeNull();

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
      act(() => {
        setActiveJobsSnapshot([makeActiveJob({ id: 'job-rm', target_name: 'Reduced Sync' })]);
      });
      expect(screen.getByRole('region', { name: '后台运行任务' })).toBeInTheDocument();

      act(() => {
        setActiveJobsSnapshot([]);
      });
      expect(container.querySelector('section[data-state]')).toBeNull();
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });

  it('prevents duplicate control requests per job and suppresses late side effects after unmount', async () => {
    const user = userEvent.setup();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    let resolvePause!: (val: { ok: boolean }) => void;
    const calls = installFetchRouter({
      'POST /api/jobs/job-lock/pause': () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolvePause = resolve;
        }),
    });

    setActiveJobsSnapshot([makeActiveJob({ id: 'job-lock', target_name: 'Lock Sync' })]);

    const { unmount } = render(
      <ConfirmProvider>
        <ToastViewport />
        <ActiveJobsBanner />
      </ConfirmProvider>
    );

    const pauseBtn = screen.getByRole('button', { name: /暂停/ });
    await user.click(pauseBtn);
    expect(pauseBtn).toBeDisabled();
    expect(pauseBtn).toHaveAttribute('aria-busy', 'true');
    fireEvent.click(pauseBtn);
    expect(calls).toHaveLength(1);

    // Unmount before request resolves: no toast or poll trigger should fire.
    unmount();
    resolvePause({ ok: true });
    await Promise.resolve();
    await Promise.resolve();
    expect(onTriggerJobPoll).not.toHaveBeenCalled();
  });
});
