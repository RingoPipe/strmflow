import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../types/common';
import { useActiveJobPolling } from './useActiveJobPolling';

const triggerJobPollMock = vi.fn();

vi.mock('../../stores/appDomainsStore', () => ({
  triggerJobPoll: (...args: unknown[]) => triggerJobPollMock(...args),
}));

function makeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'sa_cleanup',
    target_id: 'pool-1',
    target_name: '主力并发池',
    action_label: 'SA 清理',
    phase: 'running',
    processed: 1,
    total: 3,
    started_at: '2026-05-01T10:00:00Z',
    ...overrides,
  };
}

describe('useActiveJobPolling', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-05-01T10:00:00Z'));
    triggerJobPollMock.mockReset();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('does not poll and keeps activeJob null when disabled', () => {
    const job = makeJob();
    const { result } = renderHook(() =>
      useActiveJobPolling({
        enabled: false,
        activeJobs: [job],
        matchJob: (jobs) => jobs[0],
      })
    );

    expect(triggerJobPollMock).not.toHaveBeenCalled();
    expect(result.current.activeJob).toBeNull();
    expect(result.current.elapsedSec).toBe(0);
  });

  it('polls immediately by default and skips immediate poll when pollImmediately is false', () => {
    const job = makeJob();
    const { rerender } = renderHook(
      ({ enabled, pollImmediately }) =>
        useActiveJobPolling({
          enabled,
          activeJobs: [job],
          matchJob: (jobs) => jobs[0],
          pollImmediately,
        }),
      { initialProps: { enabled: true, pollImmediately: false } }
    );

    expect(triggerJobPollMock).not.toHaveBeenCalled();

    rerender({ enabled: true, pollImmediately: true });
    expect(triggerJobPollMock).toHaveBeenCalledTimes(1);
  });

  it('tracks elapsed seconds when enabled with trackElapsed and cleans up on disable', () => {
    const job = makeJob();
    const { result, rerender, unmount } = renderHook(
      ({ enabled }) =>
        useActiveJobPolling({
          enabled,
          activeJobs: [job],
          matchJob: (jobs) => jobs[0],
          trackElapsed: true,
        }),
      { initialProps: { enabled: true } }
    );

    expect(result.current.activeJob).toEqual(job);
    expect(result.current.elapsedSec).toBe(0);

    act(() => {
      vi.advanceTimersByTime(2500);
    });
    expect(result.current.elapsedSec).toBe(2);

    rerender({ enabled: false });
    expect(result.current.activeJob).toBeNull();

    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(result.current.elapsedSec).toBe(2);

    unmount();
  });

  it('clears or preserves last matched job based on preserveLastHit', () => {
    const job = makeJob({ id: 'job-a' });
    const { result, rerender } = renderHook(
      ({ activeJobs, preserveLastHit }) =>
        useActiveJobPolling({
          enabled: true,
          activeJobs,
          matchJob: (jobs) => jobs.find((j) => j.id === 'job-a'),
          preserveLastHit,
        }),
      { initialProps: { activeJobs: [job], preserveLastHit: false } }
    );

    expect(result.current.activeJob).toEqual(job);

    rerender({ activeJobs: [], preserveLastHit: false });
    expect(result.current.activeJob).toBeNull();

    rerender({ activeJobs: [job], preserveLastHit: true });
    expect(result.current.activeJob).toEqual(job);

    rerender({ activeJobs: [], preserveLastHit: true });
    expect(result.current.activeJob).toEqual(job);
  });

  it('survives triggerJobPoll sync errors and rejected promises and cleans up timers on unmount', async () => {
    const job = makeJob();
    triggerJobPollMock.mockImplementationOnce(() => {
      throw new Error('poll sync failure');
    });

    const { result, rerender, unmount } = renderHook(
      ({ enabled }) =>
        useActiveJobPolling({
          enabled,
          activeJobs: [job],
          matchJob: (jobs) => jobs[0],
          trackElapsed: true,
        }),
      { initialProps: { enabled: true } }
    );

    act(() => {
      vi.advanceTimersByTime(1500);
    });
    expect(result.current.elapsedSec).toBe(1);

    triggerJobPollMock.mockRejectedValueOnce(new Error('poll async failure'));
    rerender({ enabled: false });
    rerender({ enabled: true });
    await act(async () => {
      await Promise.resolve();
    });

    unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});
