import type { ReactNode } from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../types/common';
import { authApi } from '../../api/auth';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useDriveJobs } from './useDriveJobs';
import { registerJobPollTrigger } from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';

function makeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'tree_pull',
    target_id: 'drv-1',
    target_name: 'Media Drive',
    action_label: '全量拉取目录树',
    phase: '拉取中',
    processed: 10,
    total: 100,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 5,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

describe('useDriveJobs', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('filters drive job kinds and resolves per-drive priority (tree_pull > drive_dedupe > drive_inc)', () => {
    const incJob = makeJob({ id: 'j-inc', kind: 'drive_inc', target_id: 'drv-1' });
    const dedupeJob = makeJob({ id: 'j-dedupe', kind: 'drive_dedupe', target_id: 'drv-1' });
    const pullJob = makeJob({ id: 'j-pull', kind: 'tree_pull', target_id: 'drv-1' });
    const otherJob = makeJob({ id: 'j-sync', kind: 'task_sync', target_id: 'task-1' });
    const drv2Dedupe = makeJob({ id: 'j-d2-dedupe', kind: 'drive_dedupe', target_id: 'drv-2' });
    const drv2Inc = makeJob({ id: 'j-d2-inc', kind: 'drive_inc', target_id: 'drv-2' });

    const { result } = renderHook(
      () =>
        useDriveJobs({
          activeJobs: [incJob, pullJob, dedupeJob, otherJob, drv2Inc, drv2Dedupe],
        }),
      { wrapper }
    );

    expect(result.current.driveActiveJobs.map((j) => j.id)).toEqual([
      'j-inc',
      'j-pull',
      'j-dedupe',
      'j-d2-inc',
      'j-d2-dedupe',
    ]);
    expect(result.current.driveJobById.get('drv-1')?.id).toBe('j-pull');
    expect(result.current.driveJobById.get('drv-2')?.id).toBe('j-d2-dedupe');
    expect(result.current.driveJobById.has('task-1')).toBe(false);
  });

  it('clears pendingJobs when matching active job arrives or after 15s timeout', () => {
    const nowSpy = vi.spyOn(Date, 'now').mockReturnValue(100_000);

    const { result, rerender } = renderHook(
      ({ activeJobs }: { activeJobs: ActiveJob[] }) => useDriveJobs({ activeJobs }),
      {
        initialProps: { activeJobs: [] as ActiveJob[] },
        wrapper,
      }
    );

    act(() => {
      result.current.setPendingJobs({
        'drv-1': { label: '拉取中', startedAt: 100_000 },
        'drv-2': { label: '增量中', startedAt: 100_000 },
        'drv-3': { label: '已超时', startedAt: 80_000 },
      });
    });

    // Trigger effect with drv-1 now active and drv-3 older than 15s (100_000 - 80_000 = 20_000)
    rerender({ activeJobs: [makeJob({ target_id: 'drv-1', kind: 'tree_pull' })] });

    expect(result.current.pendingJobs['drv-1']).toBeUndefined();
    expect(result.current.pendingJobs['drv-3']).toBeUndefined();
    expect(result.current.pendingJobs['drv-2']).toEqual({ label: '增量中', startedAt: 100_000 });

    // Rerender with an unrelated active job before timeout -> pendingJobs stays unchanged
    const prevPendingRef = result.current.pendingJobs;
    rerender({ activeJobs: [makeJob({ target_id: 'drv-other', kind: 'drive_inc' })] });
    expect(result.current.pendingJobs).toBe(prevPendingRef);

    // Advance clock past 15s and rerender with new activeJobs reference
    nowSpy.mockReturnValue(116_000);
    rerender({ activeJobs: [] });
    expect(result.current.pendingJobs['drv-2']).toBeUndefined();
  });

  it('pauses and resumes jobs and triggers job polling', async () => {
    const pauseSpy = vi.spyOn(authApi, 'pauseJob').mockResolvedValue({ ok: true });
    const resumeSpy = vi.spyOn(authApi, 'resumeJob').mockResolvedValue({ ok: true });
    const triggerJobPoll = vi.fn();
    registerJobPollTrigger(triggerJobPoll);
    const job = makeJob({ id: 'job-42', target_name: 'Movies Drive' });

    const { result } = renderHook(() => useDriveJobs({ activeJobs: [job] }), { wrapper });

    await act(async () => {
      await result.current.controlDriveJob(job, 'pause');
    });
    expect(pauseSpy).toHaveBeenCalledWith('job-42');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已暂停「Movies Drive」' })
    );
    expect(triggerJobPoll).toHaveBeenCalledTimes(1);

    await act(async () => {
      await result.current.controlDriveJob(job, 'resume');
    });
    expect(resumeSpy).toHaveBeenCalledWith('job-42');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已继续「Movies Drive」' })
    );
    expect(triggerJobPoll).toHaveBeenCalledTimes(2);
  });

  it('guards job cancellation with confirmation dialog and handles cancel vs confirm', async () => {
    const user = userEvent.setup();
    const cancelSpy = vi.spyOn(authApi, 'cancelJob').mockResolvedValue({ ok: true });
    const triggerJobPoll = vi.fn();
    registerJobPollTrigger(triggerJobPoll);
    const job = makeJob({ id: 'job-77', target_name: 'Anime Drive', action_label: '一键整合' });

    const { result } = renderHook(() => useDriveJobs({ activeJobs: [job] }), { wrapper });

    // Dismiss confirmation dialog -> no cancel API call
    let pendingPromise: Promise<void>;
    act(() => {
      pendingPromise = result.current.controlDriveJob(job, 'cancel');
    });
    expect(await screen.findByText('停止网盘任务')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await pendingPromise!;
    });
    expect(cancelSpy).not.toHaveBeenCalled();
    expect(triggerJobPoll).not.toHaveBeenCalled();

    // Confirm cancellation -> calls cancelJob
    act(() => {
      pendingPromise = result.current.controlDriveJob(job, 'cancel');
    });
    expect(await screen.findByText('停止网盘任务')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '确认停止' }));
    await act(async () => {
      await pendingPromise!;
    });

    await waitFor(() => {
      expect(cancelSpy).toHaveBeenCalledWith('job-77');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '正在安全停止「Anime Drive」...' })
    );
    expect(triggerJobPoll).toHaveBeenCalledTimes(1);
  });

  it('surfaces API errors without triggering job poll', async () => {
    vi.spyOn(authApi, 'pauseJob').mockRejectedValue(new Error('任务不存在'));
    const triggerJobPoll = vi.fn();
    registerJobPollTrigger(triggerJobPoll);
    const job = makeJob({ id: 'job-err' });

    const { result } = renderHook(() => useDriveJobs({ activeJobs: [job] }), { wrapper });

    await act(async () => {
      await result.current.controlDriveJob(job, 'pause');
    });

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '任务不存在' })
    );
    expect(triggerJobPoll).not.toHaveBeenCalled();
  });

  it('auto-expires stuck pendingJobs after 15s via timer without activeJobs changes and cleans up on unmount', () => {
    vi.useFakeTimers();
    const clearTimeoutSpy = vi.spyOn(globalThis, 'clearTimeout');
    const now = Date.now();

    const { result, unmount } = renderHook(() => useDriveJobs({ activeJobs: [] }), { wrapper });

    act(() => {
      result.current.setPendingJobs({
        'drv-stuck': { label: '全量拉取目录树', startedAt: now },
      });
    });
    expect(result.current.pendingJobs['drv-stuck']).toBeDefined();

    act(() => {
      vi.advanceTimersByTime(14_999);
    });
    expect(result.current.pendingJobs['drv-stuck']).toBeDefined();

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(result.current.pendingJobs['drv-stuck']).toBeUndefined();

    act(() => {
      result.current.setPendingJobs({
        'drv-unmount': { label: '增量同步', startedAt: Date.now() },
      });
    });
    clearTimeoutSpy.mockClear();
    unmount();
    expect(clearTimeoutSpy).toHaveBeenCalled();
  });

  it('prevents duplicate concurrent controlDriveJob calls for the same job', async () => {
    let resolvePause!: (value: { ok: boolean }) => void;
    const pauseSpy = vi.spyOn(authApi, 'pauseJob').mockImplementation(
      () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolvePause = resolve;
        })
    );
    const job = makeJob({ id: 'job-dup' });
    const { result } = renderHook(() => useDriveJobs({ activeJobs: [job] }), { wrapper });

    let firstCall!: Promise<void>;
    let secondCall!: Promise<void>;
    act(() => {
      firstCall = result.current.controlDriveJob(job, 'pause');
      secondCall = result.current.controlDriveJob(job, 'pause');
    });

    expect(pauseSpy).toHaveBeenCalledTimes(1);

    resolvePause({ ok: true });
    await act(async () => {
      await Promise.all([firstCall, secondCall]);
    });
    expect(pauseSpy).toHaveBeenCalledTimes(1);
  });

  it('evicts pendingJobs entries with non-finite startedAt immediately without hanging timers', () => {
    vi.useFakeTimers();
    const { result } = renderHook(() => useDriveJobs({ activeJobs: [] }), { wrapper });

    act(() => {
      result.current.setPendingJobs({
        'drv-nan': { label: '异常时间', startedAt: Number.NaN },
      });
    });

    act(() => {
      vi.advanceTimersByTime(10);
    });
    expect(result.current.pendingJobs['drv-nan']).toBeUndefined();
  });

  it('skips toast notifications and job polling when controlDriveJob settles after unmount', async () => {
    let resolvePause!: (value: { ok: boolean }) => void;
    vi.spyOn(authApi, 'pauseJob').mockImplementation(
      () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolvePause = resolve;
        })
    );
    const triggerJobPoll = vi.fn();
    registerJobPollTrigger(triggerJobPoll);
    const job = makeJob({ id: 'job-unmount', target_name: 'Unmount Drive' });

    const { result, unmount } = renderHook(() => useDriveJobs({ activeJobs: [job] }), { wrapper });

    let pending!: Promise<void>;
    act(() => {
      pending = result.current.controlDriveJob(job, 'pause');
    });
    unmount();

    resolvePause({ ok: true });
    await act(async () => {
      await pending;
    });

    expect(getToasts()).toHaveLength(0);
    expect(triggerJobPoll).not.toHaveBeenCalled();
  });
});
