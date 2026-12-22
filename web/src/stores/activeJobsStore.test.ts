import { describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../types/common';
import { fetchMock } from '../test/setup';
import { jsonResponse } from '../test/fixtures';
import {
  getHasActiveJobs,
  pollActiveJobs,
  resetActiveJobsStore,
  trackStartedJob,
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
});
