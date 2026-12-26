import type { ModuleTabKey } from '../../../types/common';
import type { SyncTask, TaskFolderMapping } from '../../../types/tasks';

export interface WorkspacePresets {
  taskDraft: SyncTask | null;
  dupDriveId: string;
  auditTaskId?: string;
}

export interface WorkspaceRouterActions {
  onRetryBootstrap: () => void;
  onNavigate: (tab: ModuleTabKey) => void;
  onClearPresetDupDriveId: () => void;
  onCreateTaskFromFolders: (driveId: string, selectedFolders: TaskFolderMapping[]) => void;
  onClearPresetDraft: () => void;
  onOpenDriveDuplicates: (driveId: string) => void;
  onOpenLibraryAudit?: (taskId: string) => void;
  onClearPresetAuditTaskId?: () => void;
  onOpenApprovalsModal?: () => void;
}

export interface WorkspacePanelRouterProps {
  activeTab: ModuleTabKey;
  presets: WorkspacePresets;
  actions: WorkspaceRouterActions;
}
