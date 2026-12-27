import { useMemo } from 'react';
import type { ActiveJob } from '../types/common';
import type { AppConfig } from '../types/config';
import type { SyncTask } from '../types/tasks';
import { useActiveJobs } from '../stores/activeJobsStore';
import { useAccountsDomain, useAppConfig, useDrives, useTasks } from '../stores/appDomainsStore';
import { TasksListTable } from './tasks/TasksListTable';
import { TasksListProvider } from './tasks/list/TasksListProvider';
import { useTaskEditor } from './tasks/useTaskEditor';
import { TasksPanelModals } from './tasks-panel/TasksPanelModals';
import { useSyncAllIncremental } from './tasks-panel/useSyncAllIncremental';

interface TasksPanelProps {
  activeJobs?: ActiveJob[];
  presetDraft: SyncTask | null;
  onClearPresetDraft: () => void;
  onOpenDriveDuplicates: (driveId: string) => void;
  onOpenLibraryAudit?: (taskId: string) => void;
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
  onOpenLibraryAudit,
}: TasksPanelProps & { config: AppConfig }) {
  const tasks = useTasks();
  const drives = useDrives();
  const { accounts, pools } = useAccountsDomain();
  const storeActiveJobs = useActiveJobs();
  const activeJobs = activeJobsProp ?? storeActiveJobs;
  const { syncingAll, handleSyncAllIncremental } = useSyncAllIncremental();
  const editor = useTaskEditor({
    tasks,
    drives,
    config,
    activeJobs,
    presetDraft,
    onClearPresetDraft,
  });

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
      onOpenLibraryAudit: onOpenLibraryAudit
        ? (task: SyncTask) => onOpenLibraryAudit(task.id)
        : undefined,
    }),
    [
      tasks,
      drives,
      pools,
      accounts,
      activeJobs,
      editor,
      syncingAll,
      handleSyncAllIncremental,
      onOpenLibraryAudit,
    ]
  );

  return (
    <div className="max-w-[1440px] mx-auto w-full space-y-5">
      <TasksListProvider value={tasksListValue}>
        <TasksListTable debounceSeconds={config.server.debounce_seconds} />
      </TasksListProvider>

      <TasksPanelModals
        editor={editor}
        drives={drives}
        pools={pools}
        accounts={accounts}
        config={config}
        onOpenDriveDuplicates={onOpenDriveDuplicates}
      />
    </div>
  );
}
