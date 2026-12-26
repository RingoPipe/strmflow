import {
  dashboardPanelLoader,
  drivesPanelLoader,
  embyPluginPanelLoader,
  executionRecordsViewLoader,
  fileManagerPanelLoader,
  liveLogsViewLoader,
  mediaMigrationPanelLoader,
  notifyPipelinesPanelLoader,
  oauthStudioPanelLoader,
  storagePanelLoader,
  systemSettingsPanelLoader,
  tasksPanelLoader,
  workflowsPanelLoader,
} from './panelLoaders';
import type { WorkspacePanelRouterProps } from './types';

export function ActiveWorkspacePanel({ activeTab, presets, actions }: WorkspacePanelRouterProps) {
  const {
    taskDraft: presetTaskDraft,
    dupDriveId: presetDupDriveId,
    auditTaskId: presetAuditTaskId,
  } = presets;
  const {
    onNavigate,
    onClearPresetDupDriveId,
    onCreateTaskFromFolders,
    onClearPresetDraft,
    onOpenDriveDuplicates,
    onOpenLibraryAudit,
    onClearPresetAuditTaskId,
    onOpenApprovalsModal,
  } = actions;

  const DashboardPanel = dashboardPanelLoader.getComponent();
  const OAuthStudioPanel = oauthStudioPanelLoader.getComponent();
  const DrivesPanel = drivesPanelLoader.getComponent();
  const FileManagerPanel = fileManagerPanelLoader.getComponent();
  const MediaMigrationPanel = mediaMigrationPanelLoader.getComponent();
  const TasksPanel = tasksPanelLoader.getComponent();
  const WorkflowsPanel = workflowsPanelLoader.getComponent();
  const StoragePanel = storagePanelLoader.getComponent();
  const EmbyPluginPanel = embyPluginPanelLoader.getComponent();
  const NotifyPipelinesPanel = notifyPipelinesPanelLoader.getComponent();
  const ExecutionRecordsView = executionRecordsViewLoader.getComponent();
  const LiveLogsView = liveLogsViewLoader.getComponent();
  const SystemSettingsPanel = systemSettingsPanelLoader.getComponent();

  switch (activeTab) {
    case 'dashboard':
      return <DashboardPanel onOpenApprovalsModal={onOpenApprovalsModal} onNavigate={onNavigate} />;
    case 'accounts':
      return <OAuthStudioPanel />;
    case 'drives':
      return (
        <DrivesPanel
          presetDupDriveId={presetDupDriveId}
          onClearPresetDupDriveId={onClearPresetDupDriveId}
          onCreateTaskFromFolders={onCreateTaskFromFolders}
        />
      );
    case 'files':
      return <FileManagerPanel onNavigate={onNavigate} />;
    case 'media-migrate':
      return <MediaMigrationPanel />;
    case 'tasks':
      return (
        <TasksPanel
          presetDraft={presetTaskDraft}
          onClearPresetDraft={onClearPresetDraft}
          onOpenDriveDuplicates={onOpenDriveDuplicates}
          onOpenLibraryAudit={onOpenLibraryAudit}
        />
      );
    case 'workflows':
      return <WorkflowsPanel />;
    case 'records':
      return <ExecutionRecordsView />;
    case 'storage':
      return <StoragePanel />;
    case 'emby':
      return (
        <EmbyPluginPanel
          presetAuditTaskId={presetAuditTaskId}
          onClearPresetAuditTaskId={onClearPresetAuditTaskId}
        />
      );
    case 'notify':
      return <NotifyPipelinesPanel />;
    case 'settings':
      return <SystemSettingsPanel />;
    case 'logs':
      return <LiveLogsView />;
  }
}
