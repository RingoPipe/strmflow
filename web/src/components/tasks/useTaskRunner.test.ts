import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { tasksApi } from '../../api/tasks';
import { registerJobPollTrigger } from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';
import { installFetchRouter, makeTask } from '../../test/fixtures';
import type { ActiveJob } from '../../types/common';
import { useTaskRunner } from './useTaskRunner';

describe('useTaskRunner', () => {
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('tracks activeJobs transitions, polls while running, and notifies on failed outcome', async () => {
    const task = makeTask({ id: 'task-1', name: 'Movies Sync' });
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    let statusCalls = 0;
    installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/approvals': () => [],
    });

    vi.spyOn(tasksApi, 'startRunTask').mockResolvedValue({
      started: true,
      job_id: 'job-fail-1',
      message: 'started',
    });
    vi.spyOn(tasksApi, 'getTaskRunStatus').mockImplementation(async () => {
      statusCalls += 1;
      if (statusCalls === 1) {
        return {
          job_id: 'job-fail-1',
          task_id: 'task-1',
          task_name: 'Movies Sync',
          status: 'running',
          stats: null,
          error: null,
          finished_at: null,
        };
      }
      return {
        job_id: 'job-fail-1',
        task_id: 'task-1',
        task_name: 'Movies Sync',
        status: 'failed',
        stats: null,
        error: 'remote quota exceeded',
        finished_at: '2026-12-22T10:00:00Z',
      };
    });

    const { result, rerender } = renderHook(
      ({ activeJobs }: { activeJobs: ActiveJob[] }) => useTaskRunner({ tasks: [task], activeJobs }),
      { initialProps: { activeJobs: [] as ActiveJob[] } }
    );

    await act(async () => {
      await result.current.runTask(task, 'incremental_api', false, 'skip');
    });

    // Wait for first status check returning 'running'
    await waitFor(() => {
      expect(statusCalls).toBe(1);
    });

    // Active job appears in global activeJobs list, then disappears -> triggers immediate check
    const activeJob: ActiveJob = {
      id: 'job-fail-1',
      kind: 'task_sync',
      target_id: 'task-1',
      target_name: 'Movies Sync',
      action_label: '增量同步',
      phase: 'running',
      processed: 0,
      started_at: '2026-12-22T09:59:00Z',
    };
    rerender({ activeJobs: [activeJob] });
    expect(result.current.runningTaskId).toBe('');

    rerender({ activeJobs: [] });

    await waitFor(() => {
      expect(statusCalls).toBe(2);
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'remote quota exceeded' })
      );
      expect(result.current.runningLabel).toBe('');
    });
  });

  it('cleans up tracked run state when polling getTaskRunStatus rejects', async () => {
    const task = makeTask({ id: 'task-1', name: 'Movies Sync' });
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    vi.spyOn(tasksApi, 'startRunTask').mockResolvedValue({
      started: true,
      job_id: 'job-err-1',
      message: 'started',
    });
    vi.spyOn(tasksApi, 'getTaskRunStatus').mockRejectedValue(new Error('network down'));

    const { result } = renderHook(() => useTaskRunner({ tasks: [task], activeJobs: [] }));

    await act(async () => {
      await result.current.runTask(task, 'full_tree', false, 'skip');
    });

    await waitFor(() => {
      expect(result.current.runningTaskId).toBe('');
    });
    expect(result.current.runningLabel).toBe('');
    expect(onTriggerJobPoll).toHaveBeenCalled();
  });
});
