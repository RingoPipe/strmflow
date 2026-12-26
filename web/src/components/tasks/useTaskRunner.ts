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
  pollSeq: number;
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
  const pollControllersRef = useRef<Map<string, AbortController>>(new Map());
  const inFlightStartsRef = useRef<Set<string>>(new Set());
  const mountedRef = useRef(true);

  const clearPollTimer = useCallback((jobId: string) => {
    const timer = pollTimersRef.current.get(jobId);
    if (timer !== undefined) {
      clearTimeout(timer);
      pollTimersRef.current.delete(jobId);
    }
  }, []);

  const abortPollRequest = useCallback((jobId: string) => {
    const controller = pollControllersRef.current.get(jobId);
    if (controller) {
      controller.abort();
      pollControllersRef.current.delete(jobId);
    }
  }, []);

  const setReportSafe = useCallback((next: SyncExecutionStats | null) => {
    setReport(next);
    if (!next) {
      setReportCtx(null);
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    const timers = pollTimersRef.current;
    const controllers = pollControllersRef.current;
    const tracked = trackedRunsRef.current;
    const starts = inFlightStartsRef.current;
    return () => {
      mountedRef.current = false;
      for (const timer of timers.values()) {
        clearTimeout(timer);
      }
      timers.clear();
      for (const controller of controllers.values()) {
        controller.abort();
      }
      controllers.clear();
      tracked.clear();
      starts.clear();
    };
  }, []);

  const checkTrackedRun = useCallback(
    async (jobId: string) => {
      const entry = trackedRunsRef.current.get(jobId);
      if (!entry || entry.inFlight || !mountedRef.current) return;
      clearPollTimer(jobId);
      abortPollRequest(jobId);
      const controller = new AbortController();
      pollControllersRef.current.set(jobId, controller);
      const pollSeq = entry.pollSeq + 1;
      entry.pollSeq = pollSeq;
      entry.inFlight = true;
      try {
        const outcome = await tasksApi.getTaskRunStatus(jobId, { signal: controller.signal });
        if (pollControllersRef.current.get(jobId) === controller) {
          pollControllersRef.current.delete(jobId);
        }
        if (!mountedRef.current || controller.signal.aborted) return;
        const current = trackedRunsRef.current.get(jobId);
        if (!current || current.pollSeq !== pollSeq) return;
        current.inFlight = false;

        if (!outcome || typeof outcome !== 'object') {
          trackedRunsRef.current.delete(jobId);
          setRunningTaskId((prev) => (prev === current.task.id ? '' : prev));
          setRunningLabel((prev) => (trackedRunsRef.current.size === 0 ? '' : prev));
          triggerJobPoll();
          return;
        }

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
        } else if (outcome.status === 'completed') {
          notify('success', `${current.task.name} 同步已完成`);
        } else if (outcome.status === 'failed') {
          notify('error', outcome.error || `${current.task.name} 执行失败`);
        }

        triggerJobPoll();
        await Promise.resolve(refreshTasksDomain()).catch(() => undefined);
      } catch (e: unknown) {
        if (pollControllersRef.current.get(jobId) === controller) {
          pollControllersRef.current.delete(jobId);
        }
        if (
          !mountedRef.current ||
          controller.signal.aborted ||
          (e instanceof Error && e.name === 'AbortError')
        ) {
          return;
        }
        const current = trackedRunsRef.current.get(jobId);
        if (current && current.pollSeq === pollSeq) {
          current.inFlight = false;
          trackedRunsRef.current.delete(jobId);
          setRunningTaskId((prev) => (prev === current.task.id ? '' : prev));
          setRunningLabel((prev) => (trackedRunsRef.current.size === 0 ? '' : prev));
        }
        triggerJobPoll();
      }
    },
    [abortPollRequest, clearPollTimer, triggerJobPoll]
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

  const runTask = useCallback(
    async (
      task: SyncTask,
      mode: SyncTriggerMode,
      dryRun: boolean,
      duplicatePolicy: DuplicateStrmPolicy = 'skip'
    ) => {
      if (inFlightStartsRef.current.has(task.id)) return;
      for (const tracked of trackedRunsRef.current.values()) {
        if (tracked.task.id === task.id) return;
      }
      inFlightStartsRef.current.add(task.id);
      const label = formatTaskRunLabel(mode, dryRun, duplicatePolicy);
      setRunningTaskId(task.id);
      setRunningLabel(label);
      try {
        const startedRes = await tasksApi.startRunTask(
          task.id,
          mode,
          false,
          dryRun,
          duplicatePolicy
        );
        if (!mountedRef.current) return;
        scheduleJobPoll(250);
        if (!startedRes || !startedRes.started) {
          notify('info', startedRes?.message || `任务「${task.name}」已有正在运行的后台同步任务`);
          setRunningTaskId((prev) => (prev === task.id ? '' : prev));
          setRunningLabel((prev) => (trackedRunsRef.current.size === 0 ? '' : prev));
          return;
        }
        notify('info', `已启动「${task.name}」${label}，可在顶部状态栏或日志中心查看实时进度`);
        if (startedRes.job_id) {
          clearPollTimer(startedRes.job_id);
          abortPollRequest(startedRes.job_id);
          trackedRunsRef.current.set(startedRes.job_id, {
            jobId: startedRes.job_id,
            task,
            mode,
            dryRun,
            seenActive: false,
            inFlight: false,
            pollSeq: 0,
          });
          const timer = setTimeout(() => {
            void checkTrackedRun(startedRes.job_id);
          }, 50);
          pollTimersRef.current.set(startedRes.job_id, timer);
        } else {
          setRunningTaskId((prev) => (prev === task.id ? '' : prev));
          setRunningLabel((prev) => (trackedRunsRef.current.size === 0 ? '' : prev));
        }
      } catch (e: unknown) {
        if (!mountedRef.current) return;
        notify('error', getErrorMessage(e));
        setRunningTaskId((prev) => (prev === task.id ? '' : prev));
        setRunningLabel((prev) => (trackedRunsRef.current.size === 0 ? '' : prev));
        triggerJobPoll();
      } finally {
        inFlightStartsRef.current.delete(task.id);
      }
    },
    [abortPollRequest, checkTrackedRun, clearPollTimer, scheduleJobPoll, triggerJobPoll]
  );

  const taskForReport = report
    ? reportCtx?.task || tasks.find((x) => x.id === report.task_id) || null
    : null;

  return {
    runningTaskId,
    runningLabel,
    report,
    setReport: setReportSafe,
    taskForReport,
    triggerJobPoll,
    runTask,
  };
}
