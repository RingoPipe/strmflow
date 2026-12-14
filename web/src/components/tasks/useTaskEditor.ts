import { useCallback, useEffect, useRef, useState } from 'react';
import type {
  ActiveJob,
  AppConfig,
  DriveRecord,
  DuplicateStrmPolicy,
  SyncExecutionStats,
  SyncTask,
  SyncTriggerMode,
  TaskFolderMapping,
} from '../../types';
import { tasksApi } from '../../api/tasks';
import { useJobPollTrigger } from '../../hooks/useJobPollTrigger';
import { createEmptyTask } from '../../utils/taskHelpers';
import { getErrorMessage } from '../../utils/error';
import { type TaskEditTab, getEffectiveMappings } from './taskFormHelpers';

interface TrackedTaskRun {
  jobId: string;
  task: SyncTask;
  mode: SyncTriggerMode;
  dryRun: boolean;
  seenActive: boolean;
  inFlight: boolean;
}

export interface UseTaskEditorParams {
  tasks: SyncTask[];
  drives: DriveRecord[];
  config: AppConfig;
  activeJobs?: ActiveJob[];
  presetDraft: SyncTask | null;
  onClearPresetDraft: () => void;
  onRefreshAll: () => Promise<void>;
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export function useTaskEditor({
  tasks,
  drives,
  config,
  activeJobs = [],
  presetDraft,
  onClearPresetDraft,
  onRefreshAll,
  onTriggerJobPoll,
  notify,
}: UseTaskEditorParams) {
  const { triggerNow: triggerJobPoll, schedulePoll: scheduleJobPoll } =
    useJobPollTrigger(onTriggerJobPoll);

  const [kw, setKw] = useState('');
  const [statusFilter, setStatusFilter] = useState<'all' | 'on' | 'off'>('all');
  const [driveFilter, setDriveFilter] = useState('');
  const [editing, setEditing] = useState<SyncTask | null>(null);
  const [editTab, setEditTab] = useState<TaskEditTab>('dirs');
  const [runningTaskId, setRunningTaskId] = useState('');
  const [runningLabel, setRunningLabel] = useState('');
  const [report, setReport] = useState<SyncExecutionStats | null>(null);
  const [reportCtx, setReportCtx] = useState<{
    task: SyncTask;
    mode: SyncTriggerMode;
    dryRun: boolean;
  } | null>(null);
  const [pickerDriveId, setPickerDriveId] = useState<string | null>(null);
  const trackedRunsRef = useRef<Map<string, TrackedTaskRun>>(new Map());
  const pollTimersRef = useRef<Map<string, ReturnType<typeof setTimeout>>>(new Map());
  const mountedRef = useRef(true);
  const callbacksRef = useRef({ onRefreshAll, triggerJobPoll, notify });
  callbacksRef.current = { onRefreshAll, triggerJobPoll, notify };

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
          const skipSuffix =
            (rep.duplicate_conflicts_skipped ?? 0) > 0
              ? `，跳过重名冲突 ${rep.duplicate_conflicts_skipped}`
              : '';
          callbacksRef.current.notify(
            (rep.duplicate_conflicts_skipped ?? 0) > 0 ? 'info' : 'success',
            `${current.task.name}: +${rep.strm_created} / -${rep.strm_deleted}${skipSuffix} (${rep.duration_ms}ms)`
          );
        } else if (outcome.status === 'failed') {
          callbacksRef.current.notify('error', outcome.error || `${current.task.name} 执行失败`);
        }

        callbacksRef.current.triggerJobPoll();
        await callbacksRef.current.onRefreshAll();
      } catch {
        if (!mountedRef.current) return;
        const current = trackedRunsRef.current.get(jobId);
        if (current) {
          trackedRunsRef.current.delete(jobId);
          setRunningTaskId((prev) => (prev === current.task.id ? '' : prev));
          setRunningLabel((prev) => (trackedRunsRef.current.size === 0 ? '' : prev));
        }
        callbacksRef.current.triggerJobPoll();
      }
    },
    [clearPollTimer]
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

  useEffect(() => {
    if (presetDraft) {
      setEditing(presetDraft);
      setEditTab('dirs');
      onClearPresetDraft();
    }
  }, [presetDraft, onClearPresetDraft]);

  const setMappingsOnEditing = (next: TaskFolderMapping[]) => {
    if (!editing) return;
    setEditing({
      ...editing,
      folder_mappings: next,
      cloud_monitor_path: next[0]?.cloud_path || '/',
      cloud_monitor_folder_id: next[0]?.cloud_folder_id || '',
    });
  };

  const runTask = async (
    task: SyncTask,
    mode: SyncTriggerMode,
    dryRun: boolean,
    duplicatePolicy: DuplicateStrmPolicy = 'skip'
  ) => {
    const modeName =
      mode === 'full_local'
        ? '本地挂载扫描'
        : mode === 'incremental_api'
          ? '增量同步'
          : duplicatePolicy === 'force_generate'
            ? '树同步（强制生成重名项）'
            : '按目录树同步';
    const label = dryRun ? `演练 · ${modeName}` : modeName;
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

  const saveEditing = async () => {
    if (!editing) return;
    if (!editing.name.trim() || !editing.strm_output_dir.trim()) {
      notify('error', '请填写任务名称与输出根目录');
      return;
    }
    try {
      if (editing.id) await tasksApi.updateTask(editing.id, editing);
      else await tasksApi.createTask(editing);
      setEditing(null);
      notify('success', '同步任务已保存');
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    }
  };

  const openCreateTask = () => {
    setEditing(createEmptyTask(config, drives[0]?.drive_id || ''));
    setEditTab('dirs');
  };

  const openEditTask = (t: SyncTask) => {
    const cloned = structuredClone(t);
    if (!cloned.folder_mappings || cloned.folder_mappings.length === 0) {
      cloned.folder_mappings = getEffectiveMappings(cloned);
    }
    setEditing(cloned);
    setEditTab('dirs');
  };

  const openCloneTask = (t: SyncTask) => {
    const cloned = structuredClone(t);
    cloned.id = '';
    cloned.name = `${t.name}_copy`;
    setEditing(cloned);
    setEditTab('dirs');
  };

  const confirmPickedDirs = (picked: TaskFolderMapping[]) => {
    if (!editing) return;
    const current = getEffectiveMappings(editing).filter(
      (m) => m.cloud_path && m.cloud_path !== '/'
    );
    const existingPaths = new Set(current.map((m) => m.cloud_path));
    const merged = [...current, ...picked.filter((p) => !existingPaths.has(p.cloud_path))];
    setMappingsOnEditing(merged);
  };

  const filtered = tasks.filter((t) => {
    if (statusFilter === 'on' && !t.enabled) return false;
    if (statusFilter === 'off' && t.enabled) return false;
    if (driveFilter && t.drive_id !== driveFilter) return false;
    if (
      kw.trim() &&
      !t.name.toLowerCase().includes(kw.toLowerCase()) &&
      !t.strm_output_dir.toLowerCase().includes(kw.toLowerCase())
    ) {
      return false;
    }
    return true;
  });

  const taskForReport = report
    ? reportCtx?.task || tasks.find((x) => x.id === report.task_id) || null
    : null;
  const pickerDrive = pickerDriveId ? drives.find((d) => d.drive_id === pickerDriveId) : undefined;

  return {
    kw,
    setKw,
    statusFilter,
    setStatusFilter,
    driveFilter,
    setDriveFilter,
    filtered,
    editing,
    setEditing,
    editTab,
    setEditTab,
    runningTaskId,
    runningLabel,
    report,
    setReport,
    taskForReport,
    pickerDriveId,
    setPickerDriveId,
    pickerDrive,
    triggerJobPoll,
    setMappingsOnEditing,
    runTask,
    saveEditing,
    openCreateTask,
    openEditTask,
    openCloneTask,
    confirmPickedDirs,
  };
}
