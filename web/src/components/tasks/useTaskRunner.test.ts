import { act, renderHook, waitFor } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { tasksApi } from '../../api/tasks';
import { registerJobPollTrigger } from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';
import { installFetchRouter, makeTask } from '../../test/fixtures';
import type { ActiveJob } from '../../types/common';
import type { SyncExecutionStats } from '../../types/tasks';
import { useTaskRunner } from './useTaskRunner';

function makeSyncExecutionStats(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Movies Sync',
    mode: 'full_tree',
    dry_run: false,
    strm_created: 0,
    strm_updated: 0,
    strm_deleted: 0,
    folders_fast_deleted: 0,
    meta_downloaded: 0,
    meta_uploaded: 0,
    meta_deleted_or_gc: 0,
    duplicate_siblings_spared: 0,
    wash_upgrades_refreshed: 0,
    circuit_breaker_triggered: false,
    pending_approval_id: null,
    duration_ms: 100,
    sample_actions: [],
    errors: [],
    ...overrides,
  };
}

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

  it('re-polls on the 1500ms timer, sets report on completion, and clears pending timers on unmount', async () => {
    vi.useFakeTimers();
    const task = makeTask({ id: 'task-timer', name: 'Timer Sync' });
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/approvals': () => [],
    });

    const stats = makeSyncExecutionStats({
      task_id: 'task-timer',
      strm_created: 4,
      strm_deleted: 1,
      duration_ms: 120,
    });
    const statusSpy = vi
      .spyOn(tasksApi, 'getTaskRunStatus')
      .mockResolvedValueOnce({
        job_id: 'job-timer-1',
        task_id: 'task-timer',
        task_name: 'Timer Sync',
        status: 'running',
        stats: null,
        error: null,
        finished_at: null,
      })
      .mockResolvedValueOnce({
        job_id: 'job-timer-1',
        task_id: 'task-timer',
        task_name: 'Timer Sync',
        status: 'completed',
        stats,
        error: null,
        finished_at: '2026-12-22T10:01:00Z',
      });
    vi.spyOn(tasksApi, 'startRunTask')
      .mockResolvedValueOnce({
        started: true,
        job_id: 'job-timer-1',
        message: 'started',
      })
      .mockResolvedValueOnce({
        started: true,
        job_id: 'job-unmount-1',
        message: 'started',
      });

    const { result, unmount } = renderHook(() => useTaskRunner({ tasks: [task], activeJobs: [] }));

    await act(async () => {
      await result.current.runTask(task, 'full_tree', false, 'skip');
    });

    // Advance initial 50ms check (returns 'running' and schedules 1500ms retry).
    await act(async () => {
      await vi.advanceTimersByTimeAsync(50);
    });
    expect(statusSpy).toHaveBeenCalledTimes(1);

    // Advance 1500ms retry timer (returns 'completed' with stats).
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1500);
    });
    expect(statusSpy).toHaveBeenCalledTimes(2);
    expect(result.current.report).toEqual(stats);
    expect(result.current.taskForReport).toEqual(task);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Timer Sync: +4 / -1 (120ms)' })
    );

    // Start a second run and unmount before its 50ms timer fires to verify cleanup.
    await act(async () => {
      await result.current.runTask(task, 'full_local', true);
    });
    unmount();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(statusSpy).toHaveBeenCalledTimes(2);
  });

  it('handles already-running responses, failed runs without error text, and startRunTask rejections', async () => {
    vi.useFakeTimers();
    const task = makeTask({ id: 'task-edge', name: 'Edge Sync' });
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/approvals': () => [],
    });

    const startSpy = vi
      .spyOn(tasksApi, 'startRunTask')
      .mockResolvedValueOnce({
        started: false,
        job_id: '',
        message: '',
      })
      .mockRejectedValueOnce(new Error('后端队列已满'))
      .mockResolvedValueOnce({
        started: true,
        job_id: 'job-no-err-msg',
        message: 'started',
      });
    vi.spyOn(tasksApi, 'getTaskRunStatus').mockResolvedValueOnce({
      job_id: 'job-no-err-msg',
      task_id: 'task-edge',
      task_name: 'Edge Sync',
      status: 'failed',
      stats: null,
      error: '',
      finished_at: '2026-12-22T10:02:00Z',
    });

    const { result } = renderHook(() => useTaskRunner({ tasks: [task], activeJobs: [] }));

    await act(async () => {
      await result.current.runTask(task, 'full_tree', false);
    });
    expect(result.current.runningTaskId).toBe('');
    expect(result.current.runningLabel).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: '任务「Edge Sync」已有正在运行的后台同步任务',
      })
    );

    await act(async () => {
      await result.current.runTask(task, 'full_tree', false);
    });
    expect(result.current.runningTaskId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '后端队列已满' })
    );

    await act(async () => {
      await result.current.runTask(task, 'incremental_api', false);
      await vi.advanceTimersByTimeAsync(50);
    });
    expect(startSpy).toHaveBeenCalledTimes(3);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Edge Sync 执行失败' })
    );
  });

  it('prevents concurrent duplicate startRunTask calls for the same task and clears busy state when job_id is empty', async () => {
    const task = makeTask({ id: 'task-dup-guard', name: 'Dup Guard Sync' });
    let resolveStart!: (value: { started: boolean; job_id: string; message: string }) => void;
    const startSpy = vi.spyOn(tasksApi, 'startRunTask').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveStart = resolve;
        })
    );

    const { result } = renderHook(() => useTaskRunner({ tasks: [task], activeJobs: [] }));

    let p1!: Promise<void>;
    let p2!: Promise<void>;
    act(() => {
      p1 = result.current.runTask(task, 'full_tree', false);
      p2 = result.current.runTask(task, 'full_tree', false);
    });
    expect(startSpy).toHaveBeenCalledTimes(1);
    expect(result.current.runningTaskId).toBe('task-dup-guard');

    await act(async () => {
      resolveStart({ started: true, job_id: '', message: 'started without job id' });
      await Promise.all([p1, p2]);
    });

    expect(result.current.runningTaskId).toBe('');
    expect(result.current.runningLabel).toBe('');
  });

  it('aborts in-flight getTaskRunStatus signal and skips timer scheduling when unmounted mid-start', async () => {
    vi.useFakeTimers();
    const task = makeTask({ id: 'task-abort', name: 'Abort Sync' });
    let capturedSignal: AbortSignal | undefined;
    let resolveStatus!: () => void;

    vi.spyOn(tasksApi, 'startRunTask').mockResolvedValueOnce({
      started: true,
      job_id: 'job-abort-1',
      message: 'started',
    });
    const statusSpy = vi.spyOn(tasksApi, 'getTaskRunStatus').mockImplementation(
      (_jobId, opts) =>
        new Promise((resolve) => {
          capturedSignal = opts?.signal;
          resolveStatus = () =>
            resolve({
              job_id: 'job-abort-1',
              task_id: 'task-abort',
              task_name: 'Abort Sync',
              status: 'running',
              stats: null,
              error: null,
              finished_at: null,
            });
        })
    );

    const { result, unmount } = renderHook(() => useTaskRunner({ tasks: [task], activeJobs: [] }));

    await act(async () => {
      await result.current.runTask(task, 'full_tree', false);
      await vi.advanceTimersByTimeAsync(50);
    });
    expect(statusSpy).toHaveBeenCalledTimes(1);
    expect(capturedSignal?.aborted).toBe(false);

    unmount();
    expect(capturedSignal?.aborted).toBe(true);

    await act(async () => {
      resolveStatus();
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(statusSpy).toHaveBeenCalledTimes(1);

    // Unmounting while startRunTask is still pending must not schedule any poll timer.
    let resolvePendingStart!: (value: {
      started: boolean;
      job_id: string;
      message: string;
    }) => void;
    vi.spyOn(tasksApi, 'startRunTask').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolvePendingStart = resolve;
        })
    );
    const secondHook = renderHook(() => useTaskRunner({ tasks: [task], activeJobs: [] }));
    let startPromise!: Promise<void>;
    act(() => {
      startPromise = secondHook.result.current.runTask(task, 'full_tree', false);
    });
    secondHook.unmount();
    await act(async () => {
      resolvePendingStart({ started: true, job_id: 'job-after-unmount', message: 'started' });
      await startPromise;
      await vi.advanceTimersByTimeAsync(200);
    });
    expect(statusSpy).toHaveBeenCalledTimes(1);
  });

  it('ignores duplicate runTask calls while a tracked run is active and handles malformed or stats-less outcomes', async () => {
    vi.useFakeTimers();
    const task = makeTask({ id: 'task-tracked-guard', name: 'Tracked Guard' });
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/approvals': () => [],
    });

    const startSpy = vi
      .spyOn(tasksApi, 'startRunTask')
      .mockResolvedValueOnce({
        started: true,
        job_id: 'job-tracked-1',
        message: 'started',
      })
      .mockResolvedValueOnce({
        started: true,
        job_id: 'job-malformed-1',
        message: 'started',
      });

    const statusSpy = vi
      .spyOn(tasksApi, 'getTaskRunStatus')
      .mockResolvedValueOnce({
        job_id: 'job-tracked-1',
        task_id: 'task-tracked-guard',
        task_name: 'Tracked Guard',
        status: 'completed',
        stats: null,
        error: null,
        finished_at: '2026-12-22T10:05:00Z',
      })
      .mockResolvedValueOnce(
        null as unknown as Awaited<ReturnType<typeof tasksApi.getTaskRunStatus>>
      );

    const { result } = renderHook(() => useTaskRunner({ tasks: [task], activeJobs: [] }));

    await act(async () => {
      await result.current.runTask(task, 'full_tree', false);
    });
    // Second run while job-tracked-1 is still tracked must be ignored.
    await act(async () => {
      await result.current.runTask(task, 'incremental_api', false);
    });
    expect(startSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(50);
    });
    expect(statusSpy).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Tracked Guard 同步已完成' })
    );
    expect(result.current.runningTaskId).toBe('');

    // Malformed null outcome must clear busy state without throwing.
    await act(async () => {
      await result.current.runTask(task, 'full_tree', false);
      await vi.advanceTimersByTimeAsync(50);
    });
    expect(startSpy).toHaveBeenCalledTimes(2);
    expect(result.current.runningTaskId).toBe('');
    expect(result.current.runningLabel).toBe('');
    expect(onTriggerJobPoll).toHaveBeenCalled();
  });
});
