import { useMemo, useReducer, useState } from 'react';
import type { FmEntry } from '../../../types/filemanager';
import type { SyncTask } from '../../../types/tasks';
import { fileManagerApi } from '../../../api/filemanager';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import {
  buildSyncCloudPayload,
  formatSyncCloudResultNotification,
} from './sync-cloud/syncCloudPayload';
import {
  createInitialSyncState,
  serializeSyncEditableFields,
  syncCloudReducer,
  type SetSyncFieldAction,
  type SyncCloudFormFields,
  type SyncCloudState,
  type SyncPresetKey,
} from './sync-cloud/syncCloudState';

export type { SyncPresetKey, SyncCloudFormFields, SyncCloudState };

export function useSyncCloudModal({
  driveId,
  selectedItems,
  tasks,
  defaultOutputDir,
  onDone,
}: {
  driveId: string;
  selectedItems: FmEntry[];
  tasks: SyncTask[];
  defaultOutputDir?: string;
  onDone?: () => void;
}) {
  const driveTasks = useMemo(() => tasks.filter((t) => t.drive_id === driveId), [tasks, driveId]);
  const initialTask = driveTasks[0] || null;

  const [state, dispatch] = useReducer(
    syncCloudReducer,
    { initialTask, defaultOutputDir },
    createInitialSyncState
  );
  const [baselineSnapshot, setBaselineSnapshot] = useState(() =>
    serializeSyncEditableFields(state)
  );
  const currentSnapshot = useMemo(() => serializeSyncEditableFields(state), [state]);
  const isDirty = currentSnapshot !== baselineSnapshot;

  const setField = <K extends keyof SyncCloudFormFields>(
    field: K,
    value: SyncCloudFormFields[K]
  ) => {
    dispatch({ type: 'SET_FIELD', field, value } as SetSyncFieldAction);
  };

  const toggleAdvanced = () => {
    dispatch({ type: 'TOGGLE_ADVANCED' });
  };

  const applyPreset = (key: SyncPresetKey) => {
    const task =
      key === 'task' ? driveTasks.find((x) => x.id === state.taskId) || driveTasks[0] : undefined;
    dispatch({ type: 'APPLY_PRESET', preset: key, task });
  };

  const handleTaskSelect = (nextId: string) => {
    const found = driveTasks.find((t) => t.id === nextId);
    dispatch({ type: 'SELECT_TASK', taskId: nextId, task: found });
  };

  const runSync = async (dryRun: boolean) => {
    const submittedSnapshot = currentSnapshot;
    dispatch({ type: 'SYNC_START' });
    try {
      const payload = buildSyncCloudPayload({ driveId, selectedItems, state, dryRun });
      const res = await fileManagerApi.fmSync(payload);
      dispatch({ type: 'SYNC_SUCCESS', result: res });

      const notification = formatSyncCloudResultNotification(res, dryRun);
      if (notification.shouldResetBaseline) {
        setBaselineSnapshot(submittedSnapshot);
      }
      notify(notification.type, notification.message);
      if (!dryRun) {
        onDone?.();
      }
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '同步失败'));
      dispatch({ type: 'SYNC_ERROR' });
    }
  };

  return {
    driveTasks,
    state,
    isDirty,
    setField,
    toggleAdvanced,
    applyPreset,
    handleTaskSelect,
    runSync,
  };
}
