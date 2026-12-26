import { type MutableRefObject, useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { serializeNormalized } from '../../../hooks/useConfigDraft';
import type { AppConfig, CloudStatusRule } from '../../../types/config';
import type { DriveRecord } from '../../../types/drives';
import type { SyncTask, TaskFolderMapping } from '../../../types/tasks';
import { createEmptyTask } from '../../../utils/taskHelpers';
import { applyMappingsToTask, cloneTaskAsDraft, mergePickedDirs } from '../taskEditorHelpers';
import type { TaskEditTab } from '../taskFormHelpers';
import {
  type TaskFieldErrors,
  getInitialTaskFieldErrors,
  reconcileTaskFieldErrors,
} from '../taskValidation';

export interface UseTaskDraftStateParams {
  drives: DriveRecord[];
  config: AppConfig;
  presetDraft: SyncTask | null;
  onClearPresetDraft: () => void;
  savingRef: MutableRefObject<boolean>;
}

export function useTaskDraftState({
  drives,
  config,
  presetDraft,
  onClearPresetDraft,
  savingRef,
}: UseTaskDraftStateParams) {
  const [editing, setEditingState] = useState<SyncTask | null>(null);
  const [baselineKey, setBaselineKey] = useState<string | null>(null);
  const [fieldErrors, setFieldErrors] = useState<TaskFieldErrors>({});
  const [editTab, setEditTab] = useState<TaskEditTab>('dirs');

  const editingRef = useRef<SyncTask | null>(editing);
  editingRef.current = editing;
  const mountChecksRef = useRef<CloudStatusRule[]>(config.mount_checks);
  mountChecksRef.current = config.mount_checks;

  const clearDraft = useCallback(() => {
    editingRef.current = null;
    setEditingState(null);
    setBaselineKey(null);
    setFieldErrors({});
  }, []);

  const openDraft = useCallback((draft: SyncTask) => {
    editingRef.current = draft;
    setEditingState(draft);
    setBaselineKey(serializeNormalized(draft));
    setFieldErrors(getInitialTaskFieldErrors(draft, mountChecksRef.current));
    setEditTab('dirs');
  }, []);

  const setEditing = useCallback(
    (next: SyncTask | null) => {
      if (!next) {
        if (savingRef.current) return;
        clearDraft();
        return;
      }
      const prev = editingRef.current;
      editingRef.current = next;
      if (!prev) {
        setBaselineKey(serializeNormalized(next));
        setFieldErrors(getInitialTaskFieldErrors(next, mountChecksRef.current));
      } else {
        setFieldErrors((curr) =>
          reconcileTaskFieldErrors(curr, prev, next, mountChecksRef.current)
        );
      }
      setEditingState(next);
    },
    [clearDraft, savingRef]
  );

  useEffect(() => {
    if (presetDraft && !savingRef.current) {
      openDraft(presetDraft);
      onClearPresetDraft();
    }
  }, [presetDraft, onClearPresetDraft, openDraft, savingRef]);

  const isDirty = useMemo(() => {
    if (!editing || baselineKey === null) return false;
    return serializeNormalized(editing) !== baselineKey;
  }, [baselineKey, editing]);

  const setMappingsOnEditing = useCallback(
    (next: TaskFolderMapping[]) => {
      const current = editingRef.current;
      if (!current) return;
      setEditing(applyMappingsToTask(current, next));
    },
    [setEditing]
  );

  const openCreateTask = useCallback(() => {
    if (savingRef.current) return;
    openDraft(createEmptyTask(config, drives[0]?.drive_id || '', [], drives[0]));
  }, [config, drives, openDraft, savingRef]);

  const openEditTask = useCallback(
    (task: SyncTask) => {
      if (savingRef.current) return;
      openDraft(structuredClone(task));
    },
    [openDraft, savingRef]
  );

  const openCloneTask = useCallback(
    (task: SyncTask) => {
      if (savingRef.current) return;
      openDraft(cloneTaskAsDraft(task));
    },
    [openDraft, savingRef]
  );

  const confirmPickedDirs = useCallback(
    (picked: TaskFolderMapping[]) => {
      const current = editingRef.current;
      if (!current) return;
      setMappingsOnEditing(mergePickedDirs(current, picked));
    },
    [setMappingsOnEditing]
  );

  return {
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
  };
}
