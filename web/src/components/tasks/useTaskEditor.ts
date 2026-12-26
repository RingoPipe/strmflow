import { useEffect, useRef, useState } from 'react';
import type { ActiveJob } from '../../types/common';
import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import { type TaskFieldErrors, getMissingMountCheckError } from './taskValidation';
import { useTaskDraftState } from './task-editor/useTaskDraftState';
import { useTaskFilters } from './task-editor/useTaskFilters';
import { useTaskSave } from './task-editor/useTaskSave';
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

  const { kw, setKw, statusFilter, setStatusFilter, driveFilter, setDriveFilter, filtered } =
    useTaskFilters(tasks);

  const savingRef = useRef(false);
  const {
    editing,
    setEditing,
    clearDraft,
    isDirty,
    fieldErrors,
    setFieldErrors,
    editTab,
    setEditTab,
    editingRef,
    mountChecksRef,
    setMappingsOnEditing,
    openCreateTask,
    openEditTask,
    openCloneTask,
    confirmPickedDirs,
  } = useTaskDraftState({
    drives,
    config,
    presetDraft,
    onClearPresetDraft,
    savingRef,
  });

  const { saving, saveEditing } = useTaskSave({
    editingRef,
    mountChecksRef,
    savingRef,
    setFieldErrors,
    setEditTab,
    clearDraft,
  });

  const [pickerDriveId, setPickerDriveId] = useState<string | null>(null);
  const pickerDrive = pickerDriveId ? drives.find((d) => d.drive_id === pickerDriveId) : undefined;
  const prevEditingRef = useRef<SyncTask | null>(editing);

  useEffect(() => {
    const prev = prevEditingRef.current;
    prevEditingRef.current = editing;
    if (prev && !editing) {
      setPickerDriveId(null);
      return;
    }
    if (prev && editing && prev.drive_id !== editing.drive_id) {
      setPickerDriveId(null);
    }
  }, [editing]);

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
