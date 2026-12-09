import { useEffect, useState } from 'react';
import type {
  AppConfig,
  DriveRecord,
  DuplicateStrmPolicy,
  SyncExecutionStats,
  SyncTask,
  SyncTriggerMode,
  TaskFolderMapping,
} from '../../types';
import { api } from '../../api';
import { useJobPollTrigger } from '../../hooks/useJobPollTrigger';
import { createEmptyTask } from '../../utils/taskHelpers';
import { getErrorMessage } from '../../utils/error';
import type { DryRunMenuState } from './DryRunMenu';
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
  const [editing, setEditing] = useState<SyncTask | null>(null);
  const [editTab, setEditTab] = useState<TaskEditTab>('dirs');
  const [runningTaskId, setRunningTaskId] = useState('');
  const [runningLabel, setRunningLabel] = useState('');
  const [dryRunMenu, setDryRunMenu] = useState<DryRunMenuState | null>(null);
  const [report, setReport] = useState<SyncExecutionStats | null>(null);
  const [reportCtx, setReportCtx] = useState<{
    task: SyncTask;
    mode: SyncTriggerMode;
    dryRun: boolean;
  } | null>(null);
  const [pickerDriveId, setPickerDriveId] = useState<string | null>(null);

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
    setDryRunMenu(null);
    setRunningTaskId(task.id);
    setRunningLabel(label);
    notify('info', `已启动「${task.name}」${label}，可在顶部状态栏或日志中心查看实时进度`);
    scheduleJobPoll(250);
    try {
      const rep = await api.runTask(task.id, mode, false, dryRun, duplicatePolicy);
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
    if (!editing) return;
    if (!editing.name.trim() || !editing.strm_output_dir.trim()) {
      notify('error', '请填写任务名称与输出根目录');
      return;
    }
    try {
      if (editing.id) await api.updateTask(editing.id, editing);
      else await api.createTask(editing);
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
    const merged = [
      ...current,
      ...picked.filter((p) => !existingPaths.has(p.cloud_path)),
    ];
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
  const pickerDrive = pickerDriveId
    ? drives.find((d) => d.drive_id === pickerDriveId)
    : undefined;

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
    dryRunMenu,
    setDryRunMenu,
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
