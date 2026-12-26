import type { AppConfig } from '../../types/config';
import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import type { WorkflowNode } from '../../types/workflows';
import { ControlConfigEditor } from './inspector/ControlConfigEditor';
import { IntegrationConfigEditor } from './inspector/IntegrationConfigEditor';
import { MediaMigrateConfigEditor } from './inspector/MediaMigrateConfigEditor';
import { SyncConfigEditor } from './inspector/SyncConfigEditor';
import { TriggerConfigEditor } from './inspector/TriggerConfigEditor';

export function NodeKindConfigEditor({
  selectedNode,
  config,
  drives,
  tasks,
  webhookUrl,
  visibleWebhookToken,
  rotatingToken,
  onUpdateConfig,
  onCopyWebhook,
  onRotateWebhookToken,
}: {
  selectedNode: WorkflowNode;
  config: AppConfig;
  drives: DriveRecord[];
  tasks: SyncTask[];
  webhookUrl: string;
  visibleWebhookToken: string;
  rotatingToken: boolean;
  onUpdateConfig: (patch: Record<string, unknown>) => void;
  onCopyWebhook: () => void;
  onRotateWebhookToken: () => void;
}) {
  switch (selectedNode.kind) {
    case 'trigger_cron':
    case 'trigger_webhook':
    case 'trigger_event':
      return (
        <TriggerConfigEditor
          selectedNode={selectedNode}
          drives={drives}
          tasks={tasks}
          mountChecks={config.mount_checks}
          webhookUrl={webhookUrl}
          visibleWebhookToken={visibleWebhookToken}
          rotatingToken={rotatingToken}
          onUpdateConfig={onUpdateConfig}
          onCopyWebhook={onCopyWebhook}
          onRotateWebhookToken={onRotateWebhookToken}
        />
      );

    case 'condition':
    case 'delay':
      return <ControlConfigEditor selectedNode={selectedNode} onUpdateConfig={onUpdateConfig} />;

    case 'drive_pull_tree':
    case 'drive_incremental':
    case 'drive_dedupe':
    case 'task_sync':
      return (
        <SyncConfigEditor
          selectedNode={selectedNode}
          drives={drives}
          tasks={tasks}
          onUpdateConfig={onUpdateConfig}
        />
      );

    case 'media_migrate':
      return (
        <MediaMigrateConfigEditor selectedNode={selectedNode} onUpdateConfig={onUpdateConfig} />
      );

    case 'rclone_refresh':
    case 'emby_refresh':
    case 'notify_message':
    case 'http_request':
      return (
        <IntegrationConfigEditor
          selectedNode={selectedNode}
          config={config}
          onUpdateConfig={onUpdateConfig}
        />
      );

    default:
      return null;
  }
}
