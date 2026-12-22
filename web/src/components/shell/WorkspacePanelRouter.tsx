import { Suspense, memo, useCallback, useState } from 'react';
import { AlertCircle, RefreshCw } from 'lucide-react';
import type {
  AccountDriveRole,
  AccountHealthSnapshot,
  AccountPool,
  AppConfig,
  PendingApprovalBatch,
  DriveRecord,
  GoogleAccount,
  ModuleTabKey,
  SyncTask,
  TaskFolderMapping,
} from '../../types';
import type { AppDomainKey } from '../../hooks/useAppDomains';
import { notify } from '../../stores/toastStore';
import { Skeleton } from '../ui/Status';
import { btnPrimaryCls } from '../ui/styles';
import { PanelErrorBoundary } from './PanelErrorBoundary';
import { MODULE_TAB_LABELS } from './navConfig';
import { createRetryableLazy } from './retryableLazy';

const dashboardPanelLoader = createRetryableLazy(() =>
  import('../DashboardPanel').then((m) => ({ default: m.DashboardPanel }))
);
const oauthStudioPanelLoader = createRetryableLazy(() =>
  import('../OAuthStudioPanel').then((m) => ({ default: m.OAuthStudioPanel }))
);
const drivesPanelLoader = createRetryableLazy(() =>
  import('../DrivesPanel').then((m) => ({ default: m.DrivesPanel }))
);
const fileManagerPanelLoader = createRetryableLazy(() =>
  import('../FileManagerPanel').then((m) => ({ default: m.FileManagerPanel }))
);
const tasksPanelLoader = createRetryableLazy(() =>
  import('../TasksPanel').then((m) => ({ default: m.TasksPanel }))
);
const workflowsPanelLoader = createRetryableLazy(() =>
  import('../workflows').then((m) => ({ default: m.WorkflowsPanel }))
);
const storagePanelLoader = createRetryableLazy(() =>
  import('../StoragePanel').then((m) => ({ default: m.StoragePanel }))
);
const embyPluginPanelLoader = createRetryableLazy(() =>
  import('../EmbyPluginPanel').then((m) => ({ default: m.EmbyPluginPanel }))
);
const notifyPipelinesPanelLoader = createRetryableLazy(() =>
  import('../notify-pipelines').then((m) => ({ default: m.NotifyPipelinesPanel }))
);
const executionRecordsViewLoader = createRetryableLazy(() =>
  import('../logs-center/ExecutionRecordsView').then((m) => ({
    default: m.ExecutionRecordsView,
  }))
);
const liveLogsViewLoader = createRetryableLazy(() =>
  import('../logs-center/LiveLogsView').then((m) => ({ default: m.LiveLogsView }))
);
const systemSettingsPanelLoader = createRetryableLazy(() =>
  import('../system-settings').then((m) => ({ default: m.SystemSettingsPanel }))
);

const PANEL_LOADERS_BY_TAB: Record<ModuleTabKey, { reset: () => void }> = {
  dashboard: dashboardPanelLoader,
  accounts: oauthStudioPanelLoader,
  drives: drivesPanelLoader,
  files: fileManagerPanelLoader,
  tasks: tasksPanelLoader,
  workflows: workflowsPanelLoader,
  records: executionRecordsViewLoader,
  storage: storagePanelLoader,
  emby: embyPluginPanelLoader,
  notify: notifyPipelinesPanelLoader,
  settings: systemSettingsPanelLoader,
  logs: liveLogsViewLoader,
};

function resetPanelLoader(tab: ModuleTabKey): void {
  PANEL_LOADERS_BY_TAB[tab].reset();
}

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
            className="rounded-xl border border-border-default surface-card p-5 space-y-3"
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
      <div className="rounded-xl border border-border-default surface-card p-5 space-y-3.5">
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
  approvals?: PendingApprovalBatch[];
}

interface WorkspacePresets {
  taskDraft: SyncTask | null;
  dupDriveId: string;
}

interface WorkspaceRouterActions {
  onNavigate: (tab: ModuleTabKey) => void;
  onSaveConfig: (next: AppConfig, opts?: { restore?: boolean }) => Promise<void>;
  onRefreshConfig: () => Promise<void>;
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
  onOpenApprovalsModal?: () => void;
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
  const {
    accounts,
    pools,
    accountHealth,
    accountDriveRoles,
    drives,
    tasks,
    approvals = [],
  } = domainData;
  const { taskDraft: presetTaskDraft, dupDriveId: presetDupDriveId } = presets;
  const {
    onNavigate,
    onSaveConfig,
    onRefreshConfig,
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
    onOpenApprovalsModal,
  } = actions;
  const [retryNonce, setRetryNonce] = useState(0);

  const handlePanelError = useCallback(() => {
    resetPanelLoader(activeTab);
  }, [activeTab]);

  const handlePanelRetry = useCallback(() => {
    resetPanelLoader(activeTab);
    setRetryNonce((n) => n + 1);
  }, [activeTab]);

  const handleGoDashboard = useCallback(() => {
    onNavigate('dashboard');
  }, [onNavigate]);

  if (!config) {
    if (bootstrapError) {
      return (
        <div className="mx-auto my-12 max-w-md rounded-xl border border-red-200/90 dark:border-red-900/60 surface-elevated p-6 shadow-modal space-y-4 animate-view-enter">
          <div className="flex items-start gap-3">
            <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg bg-surface-danger text-ink-danger">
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
          <div className="rounded-lg border border-border-danger/70 bg-surface-danger/70 px-3 py-2 text-xs font-mono text-ink-danger break-words">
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

  const DashboardPanel = dashboardPanelLoader.getComponent();
  const OAuthStudioPanel = oauthStudioPanelLoader.getComponent();
  const DrivesPanel = drivesPanelLoader.getComponent();
  const FileManagerPanel = fileManagerPanelLoader.getComponent();
  const TasksPanel = tasksPanelLoader.getComponent();
  const WorkflowsPanel = workflowsPanelLoader.getComponent();
  const StoragePanel = storagePanelLoader.getComponent();
  const EmbyPluginPanel = embyPluginPanelLoader.getComponent();
  const NotifyPipelinesPanel = notifyPipelinesPanelLoader.getComponent();
  const ExecutionRecordsView = executionRecordsViewLoader.getComponent();
  const LiveLogsView = liveLogsViewLoader.getComponent();
  const SystemSettingsPanel = systemSettingsPanelLoader.getComponent();

  return (
    <PanelErrorBoundary
      key={activeTab}
      activeTab={activeTab}
      panelLabel={MODULE_TAB_LABELS[activeTab]}
      onError={handlePanelError}
      onRetry={handlePanelRetry}
      onGoDashboard={handleGoDashboard}
    >
      <Suspense fallback={<ViewSkeleton />}>
        <div
          key={`${activeTab}-${retryNonce}`}
          className="w-full max-w-full min-w-0 flex-1 min-h-0 flex flex-col animate-view-enter"
        >
          {activeTab === 'dashboard' && (
            <DashboardPanel
              config={config}
              drives={drives}
              tasks={tasks}
              approvals={approvals}
              accountHealth={accountHealth}
              onOpenApprovalsModal={onOpenApprovalsModal}
              onNavigate={onNavigate}
              onRefreshAll={onRefreshDashboard}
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
              onRefreshConfig={onRefreshConfig}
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
              onRefreshConfig={onRefreshConfig}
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
          {activeTab === 'records' && <ExecutionRecordsView notify={notify} />}
          {activeTab === 'storage' && (
            <StoragePanel
              config={config}
              tasks={tasks}
              onSaveConfig={onSaveConfig}
              notify={notify}
            />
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
          {activeTab === 'logs' && <LiveLogsView notify={notify} />}
        </div>
      </Suspense>
    </PanelErrorBoundary>
  );
});
