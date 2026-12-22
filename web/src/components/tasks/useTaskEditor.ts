import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { tasksApi } from '../../api/tasks';
import { serializeNormalized } from '../../hooks/useConfigDraft';
import { focusFirstInvalidControl } from '../../hooks/useFieldErrors';
import { refreshTasksDomain } from '../../stores/appDomainsStore';
import { notify } from '../../stores/toastStore';
import type { ActiveJob } from '../../types/common';
import type { AppConfig, CloudStatusRule } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask, TaskFolderMapping } from '../../types/tasks';
import { getErrorMessage } from '../../utils/error';
import { createEmptyTask } from '../../utils/taskHelpers';
import {
  type TaskStatusFilter,
  applyMappingsToTask,
  cloneTaskAsDraft,
  filterTasks,
  mergePickedDirs,
} from './taskEditorHelpers';
import type { TaskEditTab } from './taskFormHelpers';
import {
  TASK_FIELD_TAB_MAP,
  type TaskFieldErrors,
  getInitialTaskFieldErrors,
  getMissingMountCheckError,
  getValidationToastMessage,
  reconcileTaskFieldErrors,
  validateTaskFields,
} from './taskValidation';
import { useTaskRunner } from './useTaskRunner';

export { getMissingMountCheckError, type TaskFieldErrors };

export interface UseTaskEditorParams {
  tasks: SyncTask[];
  drives: DriveRecord[];
  config: AppConfig;
  activeJobs?: ActiveJob[];
  presetDraft: SyncTask | null;
  onClearPresetDraft: () => void;
}

export function useTaskEditor({
  tasks,
  drives,
  config,
  activeJobs = [],
  presetDraft,
  onClearPresetDraft,
}: UseTaskEditorParams) {
  const { runningTaskId, runningLabel, report, setReport, taskForReport, triggerJobPoll, runTask } =
    useTaskRunner({ tasks, activeJobs });

  const [kw, setKw] = useState('');
  const [statusFilter, setStatusFilter] = useState<TaskStatusFilter>('all');
  const [driveFilter, setDriveFilter] = useState('');
  const [editing, setEditingState] = useState<SyncTask | null>(null);
  const [baselineKey, setBaselineKey] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<TaskFieldErrors>({});
  const [saving, setSaving] = useState(false);
  const [editTab, setEditTab] = useState<TaskEditTab>('dirs');
  const [pickerDriveId, setPickerDriveId] = useState<string | null>(null);

  const editingRef = useRef<SyncTask | null>(editing);
  editingRef.current = editing;
  const mountChecksRef = useRef<CloudStatusRule[]>(config.mount_checks);
  mountChecksRef.current = config.mount_checks;
  const savingRef = useRef(false);

  const openDraft = useCallback((draft: SyncTask) => {
    editingRef.current = draft;
    setEditingState(draft);
    setBaselineKey(serializeNormalized(draft));
    setFieldErrors(getInitialTaskFieldErrors(draft, mountChecksRef.current));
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
      setFieldErrors(getInitialTaskFieldErrors(next, mountChecksRef.current));
    } else {
      setFieldErrors((curr) => reconcileTaskFieldErrors(curr, prev, next, mountChecksRef.current));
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
    setEditing(applyMappingsToTask(editing, next));
  };

  const saveEditing = async () => {
    const current = editingRef.current;
    if (!current || savingRef.current) return;
    const nextErrors = validateTaskFields(current, mountChecksRef.current);
    const errorKeys = Object.keys(nextErrors) as (keyof TaskFieldErrors)[];
    if (errorKeys.length > 0) {
      setFieldErrors(nextErrors);
      setEditTab(TASK_FIELD_TAB_MAP[errorKeys[0]]);
      notify('error', getValidationToastMessage(nextErrors, errorKeys[0]));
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
      await refreshTasksDomain();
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
    openDraft(cloneTaskAsDraft(t));
  };

  const confirmPickedDirs = (picked: TaskFolderMapping[]) => {
    if (!editing) return;
    setMappingsOnEditing(mergePickedDirs(editing, picked));
  };

  const filtered = filterTasks(tasks, { kw, statusFilter, driveFilter });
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
