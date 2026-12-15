import { useState } from 'react';
import type {
  AccountPool,
  ActiveJob,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  SyncTask,
} from '../types';
import { integrationsApi } from '../api/integrations';
import { useActiveJobs } from '../stores/activeJobsStore';
import { getErrorMessage } from '../utils/error';
import { LazyModalPresence } from './UiPrimitives';
import { TaskConfiguratorModal } from './tasks/TaskConfiguratorModal';
import { TaskDirPickerModal } from './tasks/TaskDirPickerModal';
import { TaskReportModal } from './tasks/TaskReportModal';
import { TasksListTable } from './tasks/TasksListTable';
import { useTaskEditor } from './tasks/useTaskEditor';

export { createEmptyTask } from '../utils/taskHelpers';

export function TasksPanel({
  tasks,
  drives,
  pools = [],
  accounts = [],
  config,
  activeJobs: activeJobsProp,
  presetDraft,
  onClearPresetDraft,
  onOpenDriveDuplicates,
  onRefreshAll,
  onTriggerJobPoll,
  notify,
}: {
  tasks: SyncTask[];
  drives: DriveRecord[];
  pools?: AccountPool[];
  accounts?: GoogleAccount[];
  config: AppConfig;
  activeJobs?: ActiveJob[];
  presetDraft: SyncTask | null;
  onClearPresetDraft: () => void;
  onOpenDriveDuplicates: (driveId: string) => void;
  onRefreshAll: () => Promise<void>;
  onTriggerJobPoll: () => void;
  notify: (type: 'success' | 'error' | 'info', msg: string) => void;
}) {
  const storeActiveJobs = useActiveJobs();
  const activeJobs = activeJobsProp ?? storeActiveJobs;
  const [syncingAll, setSyncingAll] = useState(false);
  const editor = useTaskEditor({
    tasks,
    drives,
    config,
    activeJobs,
    presetDraft,
    onClearPresetDraft,
    onRefreshAll,
    onTriggerJobPoll,
    notify,
  });

  const handleSyncAllIncremental = async () => {
    setSyncingAll(true);
    try {
      const res = await integrationsApi.actionSyncAllIncremental();
      notify('success', res.message);
      editor.triggerJobPoll();
      void onRefreshAll();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSyncingAll(false);
    }
  };

  return (
    <div className="space-y-5">
      <TasksListTable
        tasks={tasks}
        filtered={editor.filtered}
        drives={drives}
        pools={pools}
        accounts={accounts}
        activeJobs={activeJobs}
        debounceSeconds={config.server.debounce_seconds}
        kw={editor.kw}
        statusFilter={editor.statusFilter}
        driveFilter={editor.driveFilter}
        runningTaskId={editor.runningTaskId}
        runningLabel={editor.runningLabel}
        onKwChange={editor.setKw}
        onStatusFilterChange={editor.setStatusFilter}
        onDriveFilterChange={editor.setDriveFilter}
        onCreateNew={editor.openCreateTask}
        onSyncAllIncremental={() => void handleSyncAllIncremental()}
        syncingAll={syncingAll}
        onEditTask={editor.openEditTask}
        onCloneTask={editor.openCloneTask}
        onRunTask={(task, mode, dryRun) => void editor.runTask(task, mode, dryRun)}
        onRefreshAll={onRefreshAll}
        onTriggerJobPoll={editor.triggerJobPoll}
        notify={notify}
      />

      <LazyModalPresence data={editor.report}>
        {(report, open) => (
          <TaskReportModal
            open={open}
            report={report}
            taskForReport={editor.taskForReport}
            onClose={() => editor.setReport(null)}
            onOpenDriveDuplicates={onOpenDriveDuplicates}
            onRunTask={editor.runTask}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={editor.editing}>
        {(editing, open) => (
          <TaskConfiguratorModal
            open={open}
            editing={editing}
            editTab={editor.editTab}
            dirty={editor.isDirty}
            saving={editor.saving}
            fieldErrors={editor.fieldErrors}
            drives={drives}
            pools={pools}
            accounts={accounts}
            config={config}
            onTabChange={editor.setEditTab}
            onChange={editor.setEditing}
            onSetMappings={editor.setMappingsOnEditing}
            onOpenDirPicker={(driveId) => editor.setPickerDriveId(driveId)}
            onSave={editor.saveEditing}
            onClose={() => editor.setEditing(null)}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence
        data={
          editor.pickerDriveId && editor.editing
            ? {
                driveId: editor.pickerDriveId,
                driveName: editor.pickerDrive?.drive_name || editor.pickerDriveId,
              }
            : null
        }
      >
        {(picker, open) => (
          <TaskDirPickerModal
            open={open}
            driveId={picker.driveId}
            driveName={picker.driveName}
            onConfirm={editor.confirmPickedDirs}
            onClose={() => editor.setPickerDriveId(null)}
            notify={notify}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
