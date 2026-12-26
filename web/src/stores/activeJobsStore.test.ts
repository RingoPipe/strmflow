import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../types/common';
import { fetchMock } from '../test/setup';
import { jsonResponse } from '../test/fixtures';
import {
  getActiveJobsSessionEpoch,
  getHasActiveJobs,
  isTrackedJobPending,
  pollActiveJobs,
  resetActiveJobsStore,
  setActiveJobsSnapshot,
  trackStartedJob,
  useActiveJobs,
  useActiveJobsState,
  useJobAnnouncement,
} from './activeJobsStore';

function makeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'sync',
    target_id: 'task-1',
    target_name: 'Movies Sync',
    action_label: '同步',
    phase: 'scanning',
    processed: 5,
    total: 10,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 3,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

describe('activeJobsStore', () => {
  it('discards in-flight pollActiveJobs responses that resolve after resetActiveJobsStore', async () => {
    let resolveFetch!: (resp: Response) => void;
    fetchMock.mockImplementationOnce(
      () =>
        new Promise<Response>((resolve) => {
          resolveFetch = resolve;
        })
    );

    const onCompletedJobs = vi.fn();
    const pollPromise = pollActiveJobs({ onCompletedJobs });

    // Simulate logout/401 store reset while the previous poll is still in flight
    resetActiveJobsStore();

    // Pre-reset response resolves on a later microtask
    resolveFetch(jsonResponse([makeJob()]));
    await pollPromise;

    expect(getHasActiveJobs()).toBe(false);
    expect(onCompletedJobs).not.toHaveBeenCalled();
  });

  it('emits completion when a tracked started job finishes before GET /api/jobs/active observes it', async () => {
    resetActiveJobsStore();

    trackStartedJob({
      id: 'job-fast-approval',
      kind: 'approval_execute',
      targetName: 'Anime',
      actionLabel: '放行拉取超大元数据',
    });

    fetchMock.mockResolvedValueOnce(jsonResponse([]));
    const onCompletedJobs = vi.fn();
    await pollActiveJobs({ onCompletedJobs });

    expect(onCompletedJobs).toHaveBeenCalledTimes(1);
    expect(onCompletedJobs).toHaveBeenCalledWith(['approval_execute']);

    fetchMock.mockResolvedValueOnce(jsonResponse([]));
    await pollActiveJobs({ onCompletedJobs });
    expect(onCompletedJobs).toHaveBeenCalledTimes(1);
  });

  it('ignores stale pre-start polls that resolve after trackStartedJob', async () => {
    resetActiveJobsStore();

    let resolveStalePoll!: (resp: Response) => void;
    fetchMock.mockImplementationOnce(
      () =>
        new Promise<Response>((resolve) => {
          resolveStalePoll = resolve;
        })
    );

    const onCompletedJobs = vi.fn();
    const stalePoll = pollActiveJobs({ onCompletedJobs });

    trackStartedJob({
      id: 'job-new',
      kind: 'approval_execute',
      targetName: 'Anime',
      actionLabel: '放行拉取超大元数据',
    });

    resolveStalePoll(jsonResponse([]));
    await stalePoll;
    expect(onCompletedJobs).not.toHaveBeenCalled();

    fetchMock.mockResolvedValueOnce(jsonResponse([]));
    await pollActiveJobs({ onCompletedJobs });
    expect(onCompletedJobs).toHaveBeenCalledWith(['approval_execute']);
  });

  it('notifies React hooks for active jobs, state, and announcements and tracks session epoch', () => {
    resetActiveJobsStore();
    const epochBefore = getActiveJobsSessionEpoch();

    const { result: jobsHook } = renderHook(() => useActiveJobs());
    const { result: stateHook } = renderHook(() => useActiveJobsState());
    const { result: announcementHook } = renderHook(() => useJobAnnouncement());

    expect(jobsHook.current).toEqual([]);
    expect(stateHook.current.activeJobs).toEqual([]);
    expect(announcementHook.current).toBe('');

    // Empty id is ignored by trackStartedJob and isTrackedJobPending
    trackStartedJob({ id: '', kind: 'sync', targetName: 'Ignored', actionLabel: '同步' });
    expect(isTrackedJobPending('')).toBe(false);

    trackStartedJob({ id: 'job-1', kind: 'sync', targetName: 'Movies', actionLabel: '同步' });
    // Duplicate trackStartedJob preserves existing entry without throwing
    trackStartedJob({ id: 'job-1', kind: 'sync', targetName: 'Movies', actionLabel: '同步' });
    expect(isTrackedJobPending('job-1')).toBe(true);

    const job = makeJob({ id: 'job-1', target_name: 'Movies' });
    act(() => {
      setActiveJobsSnapshot([job]);
    });
    expect(jobsHook.current).toEqual([job]);
    expect(stateHook.current.activeJobs).toEqual([job]);
    expect(getHasActiveJobs()).toBe(true);

    // Completing job triggers announcement and updates hooks
    act(() => {
      const completed = setActiveJobsSnapshot([]);
      expect(completed).toEqual(['sync']);
    });
    expect(jobsHook.current).toEqual([]);
    expect(announcementHook.current).not.toBe('');
    expect(getHasActiveJobs()).toBe(false);

    // Reset increments session epoch and clears announcement
    act(() => {
      resetActiveJobsStore();
    });
    expect(getActiveJobsSessionEpoch()).toBe(epochBefore + 1);
    expect(announcementHook.current).toBe('');
  });

  it('handles aborted signals, 401 unauthorized, and generic network errors cleanly in pollActiveJobs', async () => {
    resetActiveJobsStore();
    const onCompletedJobs = vi.fn();

    const abortCtrl = new AbortController();
    abortCtrl.abort();
    fetchMock.mockResolvedValueOnce(jsonResponse([makeJob()]));
    await pollActiveJobs({ signal: abortCtrl.signal, onCompletedJobs });
    expect(getHasActiveJobs()).toBe(false);

    fetchMock.mockRejectedValueOnce(new Response('Unauthorized', { status: 401 }));
    await expect(pollActiveJobs({ onCompletedJobs })).resolves.toBeUndefined();

    const abortErr = new Error('aborted');
    abortErr.name = 'AbortError';
    fetchMock.mockRejectedValueOnce(abortErr);
    await expect(pollActiveJobs({ onCompletedJobs })).resolves.toBeUndefined();

    fetchMock.mockRejectedValueOnce(new Error('network down'));
    await expect(pollActiveJobs({ onCompletedJobs })).resolves.toBeUndefined();
    expect(onCompletedJobs).not.toHaveBeenCalled();
  });

  it('discards stale in-flight pollActiveJobs responses after setActiveJobsSnapshot updates state directly', async () => {
    resetActiveJobsStore();

    let resolveStalePoll!: (resp: Response) => void;
    fetchMock.mockImplementationOnce(
      () =>
        new Promise<Response>((resolve) => {
          resolveStalePoll = resolve;
        })
    );

    const onCompletedJobs = vi.fn();
    const stalePoll = pollActiveJobs({ onCompletedJobs });

    const fresherJob = makeJob({ id: 'job-fresh', target_name: 'Fresh Sync', processed: 9 });
    setActiveJobsSnapshot([fresherJob]);

    resolveStalePoll(jsonResponse([makeJob({ id: 'job-stale', target_name: 'Stale Sync' })]));
    await stalePoll;

    expect(isTrackedJobPending('job-fresh')).toBe(true);
    expect(isTrackedJobPending('job-stale')).toBe(false);
    expect(onCompletedJobs).not.toHaveBeenCalled();
  });
});
