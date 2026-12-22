import { useCallback, useEffect, useRef, useState } from 'react';
import { tasksApi } from '../../api/tasks';
import { useJobPollTrigger } from '../../hooks/useJobPollTrigger';
import { refreshTasksDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import type { ActiveJob } from '../../types/common';
import type { SyncTriggerMode } from '../../types/config';
import type { DuplicateStrmPolicy, SyncExecutionStats, SyncTask } from '../../types/tasks';
import { getErrorMessage } from '../../utils/error';
import { formatTaskRunCompletionToast, formatTaskRunLabel } from './taskEditorHelpers';

interface TrackedTaskRun {
  jobId: string;
  task: SyncTask;
  mode: SyncTriggerMode;
  dryRun: boolean;
  seenActive: boolean;
  inFlight: boolean;
}

interface UseTaskRunnerParams {
  tasks: SyncTask[];
  activeJobs: ActiveJob[];
}

export function useTaskRunner({ tasks, activeJobs }: UseTaskRunnerParams) {
  const { triggerNow: triggerJobPoll, schedulePoll: scheduleJobPoll } = useJobPollTrigger();

  const [runningTaskId, setRunningTaskId] = useState('');
  const [runningLabel, setRunningLabel] = useState('');
  const [report, setReport] = useState<SyncExecutionStats | null>(null);
  const [reportCtx, setReportCtx] = useState<{
    task: SyncTask;
    mode: SyncTriggerMode;
    dryRun: boolean;
  } | null>(null);

  const trackedRunsRef = useRef<Map<string, TrackedTaskRun>>(new Map());
  const pollTimersRef = useRef<Map<string, ReturnType<typeof setTimeout>>>(new Map());
  const mountedRef = useRef(true);

  const clearPollTimer = useCallback((jobId: string) => {
    const timer = pollTimersRef.current.get(jobId);
    if (timer !== undefined) {
      clearTimeout(timer);
      pollTimersRef.current.delete(jobId);
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    const timers = pollTimersRef.current;
    const tracked = trackedRunsRef.current;
    return () => {
      mountedRef.current = false;
      for (const timer of timers.values()) {
        clearTimeout(timer);
      }
      timers.clear();
      tracked.clear();
    };
  }, []);

  const checkTrackedRun = useCallback(
    async (jobId: string) => {
      const entry = trackedRunsRef.current.get(jobId);
      if (!entry || entry.inFlight || !mountedRef.current) return;
      clearPollTimer(jobId);
      entry.inFlight = true;
      try {
        const outcome = await tasksApi.getTaskRunStatus(jobId);
        if (!mountedRef.current) return;
        const current = trackedRunsRef.current.get(jobId);
        if (!current) return;
        current.inFlight = false;

        if (outcome.status === 'running') {
          const timer = setTimeout(() => {
            void checkTrackedRun(jobId);
          }, 1500);
          pollTimersRef.current.set(jobId, timer);
          return;
        }

        trackedRunsRef.current.delete(jobId);
        setRunningTaskId((prev) => (prev === current.task.id ? '' : prev));
        setRunningLabel((prev) => (trackedRunsRef.current.size === 0 ? '' : prev));

        if (outcome.status === 'completed' && outcome.stats) {
          const rep = outcome.stats;
          setReport(rep);
          setReportCtx({ task: current.task, mode: current.mode, dryRun: current.dryRun });
          const toast = formatTaskRunCompletionToast(current.task.name, rep);
          notify(toast.type, toast.message);
        } else if (outcome.status === 'failed') {
          notify('error', outcome.error || `${current.task.name} 执行失败`);
        }

        triggerJobPoll();
        await refreshTasksDomain();
      } catch {
        if (!mountedRef.current) return;
        const current = trackedRunsRef.current.get(jobId);
        if (current) {
          trackedRunsRef.current.delete(jobId);
          setRunningTaskId((prev) => (prev === current.task.id ? '' : prev));
          setRunningLabel((prev) => (trackedRunsRef.current.size === 0 ? '' : prev));
        }
        triggerJobPoll();
      }
    },
    [clearPollTimer, triggerJobPoll]
  );

  useEffect(() => {
    const activeIds = new Set(activeJobs.filter((j) => j.kind === 'task_sync').map((j) => j.id));
    for (const [jobId, entry] of trackedRunsRef.current.entries()) {
      if (activeIds.has(jobId)) {
        entry.seenActive = true;
        setRunningTaskId((prev) => (prev === entry.task.id ? '' : prev));
      } else if (entry.seenActive && !entry.inFlight) {
        void checkTrackedRun(jobId);
      }
    }
  }, [activeJobs, checkTrackedRun]);

  const runTask = async (
    task: SyncTask,
    mode: SyncTriggerMode,
    dryRun: boolean,
    duplicatePolicy: DuplicateStrmPolicy = 'skip'
  ) => {
    const label = formatTaskRunLabel(mode, dryRun, duplicatePolicy);
    setRunningTaskId(task.id);
    setRunningLabel(label);
    try {
      const startedRes = await tasksApi.startRunTask(task.id, mode, false, dryRun, duplicatePolicy);
      scheduleJobPoll(250);
      if (!startedRes.started) {
        notify('info', startedRes.message || `任务「${task.name}」已有正在运行的后台同步任务`);
        setRunningTaskId((prev) => (prev === task.id ? '' : prev));
        setRunningLabel('');
        return;
      }
      notify('info', `已启动「${task.name}」${label}，可在顶部状态栏或日志中心查看实时进度`);
      if (startedRes.job_id) {
        trackedRunsRef.current.set(startedRes.job_id, {
          jobId: startedRes.job_id,
          task,
          mode,
          dryRun,
          seenActive: false,
          inFlight: false,
        });
        const timer = setTimeout(() => {
          void checkTrackedRun(startedRes.job_id);
        }, 50);
        pollTimersRef.current.set(startedRes.job_id, timer);
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
      setRunningTaskId((prev) => (prev === task.id ? '' : prev));
      setRunningLabel('');
      triggerJobPoll();
    }
  };

  const taskForReport = report
    ? reportCtx?.task || tasks.find((x) => x.id === report.task_id) || null
    : null;

  return {
    runningTaskId,
    runningLabel,
    report,
    setReport,
    taskForReport,
    triggerJobPoll,
    runTask,
  };
}
