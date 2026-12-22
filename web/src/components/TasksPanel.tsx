import { useCallback, useMemo, useState } from 'react';
import type { ActiveJob } from '../types/common';
import type { AppConfig } from '../types/config';
import type { SyncTask } from '../types/tasks';
import { integrationsApi } from '../api/integrations';
import { useActiveJobs } from '../stores/activeJobsStore';
import {
  refreshTasksDomain,
  triggerJobPoll,
  useAccountsDomain,
  useAppConfig,
  useDrives,
  useTasks,
} from '../stores/appDomainsStore';
import { notify } from '../stores/toastStore';
import { getErrorMessage } from '../utils/error';
import { LazyModalPresence } from './ui/LazyModalPresence';
import { createRetryableLazy } from './shell/retryableLazy';
import { TasksListTable } from './tasks/TasksListTable';
import { TasksListProvider } from './tasks/list/TasksListProvider';
import { useTaskEditor } from './tasks/useTaskEditor';
import { LazyModalSlot } from './ui/LazyModalSlot';

const taskReportModalLoader = createRetryableLazy(() =>
  import('./tasks/TaskReportModal').then((m) => ({ default: m.TaskReportModal }))
);
const taskConfiguratorModalLoader = createRetryableLazy(() =>
  import('./tasks/TaskConfiguratorModal').then((m) => ({ default: m.TaskConfiguratorModal }))
);
const taskDirPickerModalLoader = createRetryableLazy(() =>
  import('./tasks/TaskDirPickerModal').then((m) => ({ default: m.TaskDirPickerModal }))
);

interface TasksPanelProps {
  activeJobs?: ActiveJob[];
  presetDraft: SyncTask | null;
  onClearPresetDraft: () => void;
  onOpenDriveDuplicates: (driveId: string) => void;
}

export function TasksPanel(props: TasksPanelProps) {
  const config = useAppConfig();
  if (!config) return null;
  return <TasksPanelContent {...props} config={config} />;
}

function TasksPanelContent({
  config,
  activeJobs: activeJobsProp,
  presetDraft,
  onClearPresetDraft,
  onOpenDriveDuplicates,
}: TasksPanelProps & { config: AppConfig }) {
  const tasks = useTasks();
  const drives = useDrives();
  const { accounts, pools } = useAccountsDomain();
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
  });

  const handleSyncAllIncremental = useCallback(async () => {
    setSyncingAll(true);
    try {
      const res = await integrationsApi.actionSyncAllIncremental();
      notify('success', res.message);
      triggerJobPoll();
      void refreshTasksDomain();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSyncingAll(false);
    }
  }, []);

  const tasksListValue = useMemo(
    () => ({
      tasks,
      filtered: editor.filtered,
      drives,
      pools,
      accounts,
      activeJobs,
      kw: editor.kw,
      statusFilter: editor.statusFilter,
      driveFilter: editor.driveFilter,
      runningTaskId: editor.runningTaskId,
      runningLabel: editor.runningLabel,
      syncingAll,
      onKwChange: editor.setKw,
      onStatusFilterChange: editor.setStatusFilter,
      onDriveFilterChange: editor.setDriveFilter,
      onCreateNew: editor.openCreateTask,
      onSyncAllIncremental: () => void handleSyncAllIncremental(),
      onEditTask: editor.openEditTask,
      onCloneTask: editor.openCloneTask,
      onRunTask: (task: SyncTask, mode: Parameters<typeof editor.runTask>[1], dryRun: boolean) =>
        void editor.runTask(task, mode, dryRun),
    }),
    [tasks, drives, pools, accounts, activeJobs, editor, syncingAll, handleSyncAllIncremental]
  );

  return (
    <div className="space-y-5">
      <TasksListProvider value={tasksListValue}>
        <TasksListTable debounceSeconds={config.server.debounce_seconds} />
      </TasksListProvider>

      <LazyModalPresence data={editor.report}>
        {(report, open) => (
          <LazyModalSlot
            loader={taskReportModalLoader}
            open={open}
            label="同步运行结果"
            contextDescription="当前任务列表状态已保留"
            onClose={() => editor.setReport(null)}
            render={(TaskReportModal) => (
              <TaskReportModal
                open={open}
                report={report}
                taskForReport={editor.taskForReport}
                onClose={() => editor.setReport(null)}
                onOpenDriveDuplicates={onOpenDriveDuplicates}
                onRunTask={editor.runTask}
              />
            )}
          />
        )}
      </LazyModalPresence>

      <LazyModalPresence data={editor.editing}>
        {(editing, open) => (
          <LazyModalSlot
            loader={taskConfiguratorModalLoader}
            open={open}
            label={editing.id ? '编辑同步任务' : '新建同步任务'}
            contextDescription="当前任务列表与筛选状态已保留"
            onClose={() => !editor.saving && editor.setEditing(null)}
            render={(TaskConfiguratorModal) => (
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
          <LazyModalSlot
            loader={taskDirPickerModalLoader}
            open={open}
            label="选择云端目录"
            contextDescription="当前任务配置表单已保留"
            onClose={() => editor.setPickerDriveId(null)}
            render={(TaskDirPickerModal) => (
              <TaskDirPickerModal
                open={open}
                driveId={picker.driveId}
                driveName={picker.driveName}
                onConfirm={editor.confirmPickedDirs}
                onClose={() => editor.setPickerDriveId(null)}
              />
            )}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
