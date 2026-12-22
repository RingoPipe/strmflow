import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type {
  ActiveJob,
  AppConfig,
  CloudStatusRule,
  DriveRecord,
  DuplicateStrmPolicy,
  SyncExecutionStats,
  SyncTask,
  SyncTriggerMode,
  TaskFolderMapping,
} from '../../types';
import { tasksApi } from '../../api/tasks';
import { serializeNormalized } from '../../hooks/useConfigDraft';
import { focusFirstInvalidControl } from '../../hooks/useFieldErrors';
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

export type TaskFieldErrors = Partial<
  Record<
    | 'name'
    | 'strm_output_dir'
    | 'mount_check_group_id'
    | 'folder_mappings'
    | 'strm_mode'
    | 'cloud_base_url',
    string
  >
>;

const TASK_FIELD_TAB_MAP: Record<keyof TaskFieldErrors, TaskEditTab> = {
  name: 'dirs',
  strm_output_dir: 'dirs',
  mount_check_group_id: 'dirs',
  folder_mappings: 'dirs',
  strm_mode: 'strm',
  cloud_base_url: 'strm',
};

export function getMissingMountCheckError(
  mountCheckGroupId: string | undefined,
  mountChecks: CloudStatusRule[]
): string | undefined {
  const groupId = (mountCheckGroupId || '').trim();
  if (!groupId) return undefined;
  const exists = mountChecks.some((rule) => rule.id.trim() === groupId);
  if (exists) return undefined;
  return `关联的掉盘检测规则（${groupId}）已不存在，请重新选择有效检测组或改为「不启用」`;
}

function validateTaskFields(task: SyncTask, mountChecks: CloudStatusRule[]): TaskFieldErrors {
  const errors: TaskFieldErrors = {};
  if (!task.name.trim()) {
    errors.name = '请填写任务名称';
  }
  if (!task.strm_output_dir.trim()) {
    errors.strm_output_dir = '请填写 STRM 输出根目录';
  }
  const missingMountErr = getMissingMountCheckError(task.mount_check_group_id, mountChecks);
  if (missingMountErr) {
    errors.mount_check_group_id = missingMountErr;
  }
  const mappings = getEffectiveMappings(task);
  if (!mappings.some((m) => m.cloud_path.trim())) {
    errors.folder_mappings = '请至少填写一条监控目录路径';
  }
  if (!task.strm_mode) {
    errors.strm_mode = '请选择内容生成模式';
  }
  if (task.strm_mode === 'cloud' && !task.cloud_base_url.trim()) {
    errors.cloud_base_url = '远程直链模式下请填写服务地址 (Base URL)';
  }
  return errors;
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
  const [editing, setEditingState] = useState<SyncTask | null>(null);
  const [baselineKey, setBaselineKey] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<TaskFieldErrors>({});
  const [saving, setSaving] = useState(false);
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
          const skipParts: string[] = [];
          if ((rep.duplicate_conflicts_skipped ?? 0) > 0) {
            skipParts.push(`跳过重名冲突 ${rep.duplicate_conflicts_skipped}`);
          }
          if ((rep.meta_oversize_skipped ?? 0) > 0) {
            skipParts.push(`跳过超大元数据 ${rep.meta_oversize_skipped}`);
          }
          const skipSuffix = skipParts.length > 0 ? `，${skipParts.join('，')}` : '';
          callbacksRef.current.notify(
            skipParts.length > 0 ? 'info' : 'success',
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

  const editingRef = useRef<SyncTask | null>(editing);
  editingRef.current = editing;
  const mountChecksRef = useRef<CloudStatusRule[]>(config.mount_checks);
  mountChecksRef.current = config.mount_checks;
  const savingRef = useRef(false);

  const openDraft = useCallback((draft: SyncTask) => {
    editingRef.current = draft;
    setEditingState(draft);
    setBaselineKey(serializeNormalized(draft));
    const missingMountErr = getMissingMountCheckError(
      draft.mount_check_group_id,
      mountChecksRef.current
    );
    setFieldErrors(missingMountErr ? { mount_check_group_id: missingMountErr } : {});
    setEditTab('dirs');
  }, []);

  const setEditing = useCallback((next: SyncTask | null) => {
    if (!next) {
      if (savingRef.current) return;
      editingRef.current = null;
      setEditingState(null);
      setBaselineKey(null);
      setFieldErrors({});
      return;
    }
    const prev = editingRef.current;
    editingRef.current = next;
    if (!prev) {
      setBaselineKey(serializeNormalized(next));
      const missingMountErr = getMissingMountCheckError(
        next.mount_check_group_id,
        mountChecksRef.current
      );
      setFieldErrors(missingMountErr ? { mount_check_group_id: missingMountErr } : {});
    } else {
      setFieldErrors((curr) => {
        const nextErrors: TaskFieldErrors = { ...curr };
        let changed = false;
        if (nextErrors.name && prev.name !== next.name) {
          delete nextErrors.name;
          changed = true;
        }
        if (nextErrors.strm_output_dir && prev.strm_output_dir !== next.strm_output_dir) {
          delete nextErrors.strm_output_dir;
          changed = true;
        }
        if (prev.mount_check_group_id !== next.mount_check_group_id) {
          const missingMountErr = getMissingMountCheckError(
            next.mount_check_group_id,
            mountChecksRef.current
          );
          if (missingMountErr !== nextErrors.mount_check_group_id) {
            if (missingMountErr) {
              nextErrors.mount_check_group_id = missingMountErr;
            } else {
              delete nextErrors.mount_check_group_id;
            }
            changed = true;
          }
        }
        if (
          nextErrors.folder_mappings &&
          (prev.folder_mappings !== next.folder_mappings ||
            prev.cloud_monitor_path !== next.cloud_monitor_path)
        ) {
          delete nextErrors.folder_mappings;
          changed = true;
        }
        if (nextErrors.strm_mode && prev.strm_mode !== next.strm_mode) {
          delete nextErrors.strm_mode;
          changed = true;
        }
        if (
          nextErrors.cloud_base_url &&
          (prev.cloud_base_url !== next.cloud_base_url || next.strm_mode !== 'cloud')
        ) {
          delete nextErrors.cloud_base_url;
          changed = true;
        }
        return changed ? nextErrors : curr;
      });
    }
    setEditingState(next);
  }, []);

  useEffect(() => {
    if (presetDraft) {
      openDraft(presetDraft);
      onClearPresetDraft();
    }
  }, [presetDraft, onClearPresetDraft, openDraft]);

  const isDirty = useMemo(() => {
    if (!editing || baselineKey === null) return false;
    return serializeNormalized(editing) !== baselineKey;
  }, [baselineKey, editing]);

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

  const saveEditing = async () => {
    const current = editingRef.current;
    if (!current || savingRef.current) return;
    const nextErrors = validateTaskFields(current, mountChecksRef.current);
    const errorKeys = Object.keys(nextErrors) as (keyof TaskFieldErrors)[];
    if (errorKeys.length > 0) {
      setFieldErrors(nextErrors);
      setEditTab(TASK_FIELD_TAB_MAP[errorKeys[0]]);
      const toastMsg =
        nextErrors.name || nextErrors.strm_output_dir
          ? '请填写任务名称与输出根目录'
          : (nextErrors[errorKeys[0]] ?? '请检查必填项');
      notify('error', toastMsg);
      if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
        window.requestAnimationFrame(() => focusFirstInvalidControl());
      } else {
        focusFirstInvalidControl();
      }
      return;
    }
    setFieldErrors({});
    savingRef.current = true;
    setSaving(true);
    try {
      if (current.id) await tasksApi.updateTask(current.id, current);
      else await tasksApi.createTask(current);
      editingRef.current = null;
      setEditingState(null);
      setBaselineKey(null);
      setFieldErrors({});
      notify('success', '同步任务已保存');
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      savingRef.current = false;
      setSaving(false);
    }
  };

  const openCreateTask = () => {
    openDraft(createEmptyTask(config, drives[0]?.drive_id || ''));
  };

  const openEditTask = (t: SyncTask) => {
    openDraft(structuredClone(t));
  };

  const openCloneTask = (t: SyncTask) => {
    const cloned = structuredClone(t);
    cloned.id = '';
    cloned.name = `${t.name}_copy`;
    openDraft(cloned);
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
    isDirty,
    saving,
    fieldErrors,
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
