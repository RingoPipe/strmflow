import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type {
  AppConfig,
  DriveRecord,
  DuplicateStrmPolicy,
  SyncExecutionStats,
  SyncTask,
  SyncTriggerMode,
  TaskFolderMapping,
} from '../../types';
import { tasksApi } from '../../api/tasks';
import { serializeNormalized } from '../../hooks/useConfigDraft';
import { useJobPollTrigger } from '../../hooks/useJobPollTrigger';
import { createEmptyTask } from '../../utils/taskHelpers';
import { getErrorMessage } from '../../utils/error';
import { type TaskEditTab, getEffectiveMappings } from './taskFormHelpers';

export interface UseTaskEditorParams {
  tasks: SyncTask[];
  drives: DriveRecord[];
  config: AppConfig;
  presetDraft: SyncTask | null;
  onClearPresetDraft: () => void;
  onRefreshAll: () => Promise<void>;
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}

export type TaskFieldErrors = Partial<Record<'name' | 'strm_output_dir', string>>;

const TASK_FIELD_TAB_MAP: Record<keyof TaskFieldErrors, TaskEditTab> = {
  name: 'dirs',
  strm_output_dir: 'dirs',
};

function validateTaskFields(task: SyncTask): TaskFieldErrors {
  const errors: TaskFieldErrors = {};
  if (!task.name.trim()) {
    errors.name = '请填写任务名称';
  }
  if (!task.strm_output_dir.trim()) {
    errors.strm_output_dir = '请填写 STRM 输出根目录';
  }
  return errors;
}

export function useTaskEditor({
  tasks,
  drives,
  config,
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

  const editingRef = useRef<SyncTask | null>(editing);
  editingRef.current = editing;
  const savingRef = useRef(false);

  const openDraft = useCallback((draft: SyncTask) => {
    editingRef.current = draft;
    setEditingState(draft);
    setBaselineKey(serializeNormalized(draft));
    setFieldErrors({});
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
      setFieldErrors({});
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
    notify('info', `已启动「${task.name}」${label}，可在顶部状态栏或日志中心查看实时进度`);
    scheduleJobPoll(250);
    try {
      const rep = await tasksApi.runTask(task.id, mode, false, dryRun, duplicatePolicy);
      setReport(rep);
      setReportCtx({ task, mode, dryRun });
      const skipSuffix =
        (rep.duplicate_conflicts_skipped ?? 0) > 0
          ? `，跳过重名冲突 ${rep.duplicate_conflicts_skipped}`
          : '';
      notify(
        (rep.duplicate_conflicts_skipped ?? 0) > 0 ? 'info' : 'success',
        `${task.name}: +${rep.strm_created} / -${rep.strm_deleted}${skipSuffix} (${rep.duration_ms}ms)`
      );
      await onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setRunningTaskId('');
      setRunningLabel('');
      triggerJobPoll();
    }
  };

  const saveEditing = async () => {
    const current = editingRef.current;
    if (!current || savingRef.current) return;
    const nextErrors = validateTaskFields(current);
    const errorKeys = Object.keys(nextErrors) as (keyof TaskFieldErrors)[];
    if (errorKeys.length > 0) {
      setFieldErrors(nextErrors);
      setEditTab(TASK_FIELD_TAB_MAP[errorKeys[0]]);
      notify('error', '请填写任务名称与输出根目录');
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
    const cloned = structuredClone(t);
    if (!cloned.folder_mappings || cloned.folder_mappings.length === 0) {
      cloned.folder_mappings = getEffectiveMappings(cloned);
    }
    openDraft(cloned);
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
