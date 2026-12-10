import { Suspense, lazy, memo } from 'react';
import { AlertCircle, RefreshCw } from 'lucide-react';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  AppConfig,
  DriveRecord,
  GoogleAccount,
  ModuleTabKey,
  SyncTask,
  TaskFolderMapping,
} from '../../types';
import type { AppDomainKey } from '../../hooks/useAppDomains';
import { notify } from '../../stores/toastStore';
import { ErrorBoundary } from '../ErrorBoundary';
import { Skeleton, btnPrimaryCls } from '../UiPrimitives';

const DashboardPanel = lazy(() =>
  import('../DashboardPanel').then((m) => ({ default: m.DashboardPanel }))
);
const OAuthStudioPanel = lazy(() =>
  import('../OAuthStudioPanel').then((m) => ({ default: m.OAuthStudioPanel }))
);
const DrivesPanel = lazy(() => import('../DrivesPanel').then((m) => ({ default: m.DrivesPanel })));
const FileManagerPanel = lazy(() =>
  import('../FileManagerPanel').then((m) => ({ default: m.FileManagerPanel }))
);
const TasksPanel = lazy(() => import('../TasksPanel').then((m) => ({ default: m.TasksPanel })));
const WorkflowsPanel = lazy(() =>
  import('../workflows').then((m) => ({ default: m.WorkflowsPanel }))
);
const StoragePanel = lazy(() =>
  import('../StoragePanel').then((m) => ({ default: m.StoragePanel }))
);
const EmbyPluginPanel = lazy(() =>
  import('../EmbyPluginPanel').then((m) => ({ default: m.EmbyPluginPanel }))
);
const NotifyPipelinesPanel = lazy(() =>
  import('../notify-pipelines').then((m) => ({ default: m.NotifyPipelinesPanel }))
);
const LogsCenterPanel = lazy(() =>
  import('../LogsCenterPanel').then((m) => ({ default: m.LogsCenterPanel }))
);
const SystemSettingsPanel = lazy(() =>
  import('../system-settings').then((m) => ({ default: m.SystemSettingsPanel }))
);

export function ViewSkeleton() {
  return (
    <div
      className="space-y-5 animate-view-enter"
      role="status"
      aria-busy="true"
      aria-label="加载中"
    >
      <div className="grid grid-cols-1 sm:grid-cols-2 xl:grid-cols-4 gap-4">
        {[0, 1, 2, 3].map((idx) => (
          <div
            key={idx}
            className="rounded-xl border border-slate-200/80 dark:border-zinc-800/90 surface-card p-5 space-y-3"
          >
            <div className="flex items-center justify-between">
              <Skeleton className="h-3.5 w-24" />
              <Skeleton className="h-8 w-8 rounded-lg" />
            </div>
            <Skeleton className="h-7 w-28" />
            <Skeleton className="h-3 w-36" />
          </div>
        ))}
      </div>
      <div className="rounded-xl border border-slate-200/80 dark:border-zinc-800/90 surface-card p-5 space-y-3.5">
        <Skeleton className="h-4 w-44" />
        <div className="space-y-2.5 pt-1">
          <Skeleton className="h-10 w-full rounded-lg" />
          <Skeleton className="h-10 w-full rounded-lg" />
          <Skeleton className="h-10 w-4/5 rounded-lg" />
        </div>
      </div>
    </div>
  );
}

interface WorkspaceBootstrapState {
  config: AppConfig | null;
  error: string | null;
  loading: boolean;
  onRetry: () => void;
}

interface WorkspaceDomainData {
  accounts: GoogleAccount[];
  pools: AccountPool[];
  accountHealth: AccountHealthSnapshot[];
  accountDriveRoles: AccountDriveRole[];
  drives: DriveRecord[];
  tasks: SyncTask[];
}

interface WorkspacePresets {
  taskDraft: SyncTask | null;
  dupDriveId: string;
}

interface WorkspaceRouterActions {
  onNavigate: (tab: ModuleTabKey) => void;
  onUnauthorized: () => void;
  onSaveConfig: (next: AppConfig) => Promise<void>;
  onTriggerJobPoll: () => void;
  onRefreshDashboard: () => Promise<void>;
  onRefreshAccounts: () => Promise<void>;
  onRefreshDrives: (extra?: AppDomainKey[]) => Promise<void>;
  onRefreshFiles: () => Promise<void>;
  onRefreshTasks: () => Promise<void>;
  onClearPresetDupDriveId: () => void;
  onCreateTaskFromFolders: (driveId: string, selectedFolders: TaskFolderMapping[]) => void;
  onClearPresetDraft: () => void;
  onOpenDriveDuplicates: (driveId: string) => void;
}

interface WorkspacePanelRouterProps {
  activeTab: ModuleTabKey;
  bootstrap: WorkspaceBootstrapState;
  domainData: WorkspaceDomainData;
  presets: WorkspacePresets;
  actions: WorkspaceRouterActions;
}

export const WorkspacePanelRouter = memo(function WorkspacePanelRouter({
  activeTab,
  bootstrap,
  domainData,
  presets,
  actions,
}: WorkspacePanelRouterProps) {
  const {
    config,
    error: bootstrapError,
    loading: bootstrapping,
    onRetry: onRetryBootstrap,
  } = bootstrap;
  const { accounts, pools, accountHealth, accountDriveRoles, drives, tasks } = domainData;
  const { taskDraft: presetTaskDraft, dupDriveId: presetDupDriveId } = presets;
  const {
    onNavigate,
    onUnauthorized,
    onSaveConfig,
    onTriggerJobPoll,
    onRefreshDashboard,
    onRefreshAccounts,
    onRefreshDrives,
    onRefreshFiles,
    onRefreshTasks,
    onClearPresetDupDriveId,
    onCreateTaskFromFolders,
    onClearPresetDraft,
    onOpenDriveDuplicates,
  } = actions;
  if (!config) {
    if (bootstrapError) {
      return (
        <div className="mx-auto my-12 max-w-md rounded-xl border border-red-200/90 dark:border-red-900/60 surface-elevated p-6 shadow-modal space-y-4 animate-view-enter">
          <div className="flex items-start gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-red-50 dark:bg-red-950/60 text-red-600 dark:text-red-400">
              <AlertCircle className="h-5 w-5" />
            </div>
            <div className="min-w-0">
              <h2 className="text-sm font-semibold text-slate-900 dark:text-zinc-100">
                初始化加载失败
              </h2>
              <p className="mt-1 text-xs text-ink-muted leading-relaxed">
                未能从后端获取应用配置，可能是服务正在重启、反向代理异常或网络连接中断。
              </p>
            </div>
          </div>
          <div className="rounded-lg border border-red-200/70 dark:border-red-900/50 bg-red-50/70 dark:bg-red-950/35 px-3 py-2 text-xs font-mono text-red-700 dark:text-red-300 break-words">
            {bootstrapError}
          </div>
          <div className="flex items-center justify-end gap-2">
            <button
              type="button"
              disabled={bootstrapping}
              onClick={onRetryBootstrap}
              className={btnPrimaryCls}
            >
              <RefreshCw className={`h-3.5 w-3.5 ${bootstrapping ? 'animate-spin' : ''}`} />
              {bootstrapping ? '重试中...' : '重试'}
            </button>
          </div>
        </div>
      );
    }
    return <ViewSkeleton />;
  }

  return (
    <ErrorBoundary key={activeTab} scope="panel" resetKey={activeTab}>
      <Suspense fallback={<ViewSkeleton />}>
        <div key={activeTab} className="animate-view-enter">
          {activeTab === 'dashboard' && (
            <DashboardPanel
              config={config}
              drives={drives}
              tasks={tasks}
              onNavigate={onNavigate}
              onRefreshAll={onRefreshDashboard}
              onUnauthorized={onUnauthorized}
              notify={notify}
            />
          )}
          {activeTab === 'accounts' && (
            <OAuthStudioPanel
              config={config}
              accounts={accounts}
              pools={pools}
              accountHealth={accountHealth}
              accountDriveRoles={accountDriveRoles}
              drives={drives}
              onTriggerJobPoll={onTriggerJobPoll}
              onSaveConfig={onSaveConfig}
              onRefreshAll={onRefreshAccounts}
              notify={notify}
            />
          )}
          {activeTab === 'drives' && (
            <DrivesPanel
              drives={drives}
              accounts={accounts}
              pools={pools}
              accountDriveRoles={accountDriveRoles}
              presetDupDriveId={presetDupDriveId}
              onClearPresetDupDriveId={onClearPresetDupDriveId}
              onRefreshAll={onRefreshDrives}
              onTriggerJobPoll={onTriggerJobPoll}
              onCreateTaskFromFolders={onCreateTaskFromFolders}
              notify={notify}
            />
          )}
          {activeTab === 'files' && (
            <FileManagerPanel
              tasks={tasks}
              drives={drives}
              onRefreshAll={onRefreshFiles}
              notify={notify}
            />
          )}
          {activeTab === 'tasks' && (
            <TasksPanel
              tasks={tasks}
              drives={drives}
              pools={pools}
              accounts={accounts}
              config={config}
              presetDraft={presetTaskDraft}
              onClearPresetDraft={onClearPresetDraft}
              onOpenDriveDuplicates={onOpenDriveDuplicates}
              onRefreshAll={onRefreshTasks}
              onTriggerJobPoll={onTriggerJobPoll}
              notify={notify}
            />
          )}
          {activeTab === 'workflows' && (
            <WorkflowsPanel
              config={config}
              drives={drives}
              tasks={tasks}
              onTriggerJobPoll={onTriggerJobPoll}
              notify={notify}
            />
          )}
          {activeTab === 'records' && <LogsCenterPanel mode="records" notify={notify} />}
          {activeTab === 'storage' && (
            <StoragePanel config={config} onSaveConfig={onSaveConfig} notify={notify} />
          )}
          {activeTab === 'emby' && (
            <EmbyPluginPanel
              config={config}
              tasks={tasks}
              onSaveConfig={onSaveConfig}
              notify={notify}
            />
          )}
          {activeTab === 'notify' && (
            <NotifyPipelinesPanel config={config} onSaveConfig={onSaveConfig} notify={notify} />
          )}
          {activeTab === 'settings' && (
            <SystemSettingsPanel config={config} onSaveConfig={onSaveConfig} notify={notify} />
          )}
          {activeTab === 'logs' && <LogsCenterPanel mode="logs" notify={notify} />}
        </div>
      </Suspense>
    </ErrorBoundary>
  );
});
