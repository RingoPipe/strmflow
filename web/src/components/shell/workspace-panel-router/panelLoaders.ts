import type { ModuleTabKey } from '../../../types/common';
import { createRetryableLazy } from '../retryableLazy';

export const dashboardPanelLoader = createRetryableLazy(() =>
  import('../../DashboardPanel').then((m) => ({ default: m.DashboardPanel }))
);
export const oauthStudioPanelLoader = createRetryableLazy(() =>
  import('../../OAuthStudioPanel').then((m) => ({ default: m.OAuthStudioPanel }))
);
export const drivesPanelLoader = createRetryableLazy(() =>
  import('../../DrivesPanel').then((m) => ({ default: m.DrivesPanel }))
);
export const fileManagerPanelLoader = createRetryableLazy(() =>
  import('../../FileManagerPanel').then((m) => ({ default: m.FileManagerPanel }))
);
export const mediaMigrationPanelLoader = createRetryableLazy(() =>
  import('../../media-migration').then((m) => ({ default: m.MediaMigrationPanel }))
);
export const tasksPanelLoader = createRetryableLazy(() =>
  import('../../TasksPanel').then((m) => ({ default: m.TasksPanel }))
);
export const workflowsPanelLoader = createRetryableLazy(() =>
  import('../../workflows').then((m) => ({ default: m.WorkflowsPanel }))
);
export const storagePanelLoader = createRetryableLazy(() =>
  import('../../StoragePanel').then((m) => ({ default: m.StoragePanel }))
);
export const embyPluginPanelLoader = createRetryableLazy(() =>
  import('../../EmbyPluginPanel').then((m) => ({ default: m.EmbyPluginPanel }))
);
export const notifyPipelinesPanelLoader = createRetryableLazy(() =>
  import('../../notify-pipelines').then((m) => ({ default: m.NotifyPipelinesPanel }))
);
export const executionRecordsViewLoader = createRetryableLazy(() =>
  import('../../logs-center/ExecutionRecordsView').then((m) => ({
    default: m.ExecutionRecordsView,
  }))
);
export const liveLogsViewLoader = createRetryableLazy(() =>
  import('../../logs-center/LiveLogsView').then((m) => ({ default: m.LiveLogsView }))
);
export const systemSettingsPanelLoader = createRetryableLazy(() =>
  import('../../system-settings').then((m) => ({ default: m.SystemSettingsPanel }))
);

const PANEL_LOADERS_BY_TAB: Record<ModuleTabKey, { reset: () => void }> = {
  dashboard: dashboardPanelLoader,
  accounts: oauthStudioPanelLoader,
  drives: drivesPanelLoader,
  files: fileManagerPanelLoader,
  'media-migrate': mediaMigrationPanelLoader,
  tasks: tasksPanelLoader,
  workflows: workflowsPanelLoader,
  records: executionRecordsViewLoader,
  storage: storagePanelLoader,
  emby: embyPluginPanelLoader,
  notify: notifyPipelinesPanelLoader,
  settings: systemSettingsPanelLoader,
  logs: liveLogsViewLoader,
};

export function resetPanelLoader(tab: ModuleTabKey): void {
  PANEL_LOADERS_BY_TAB[tab]?.reset();
}
