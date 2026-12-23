import type { DriveRecord } from '../../types/drives';
import type { SyncTask } from '../../types/tasks';
import type { WorkflowDefinition } from '../../types/workflows';
import { buildNightlyTreeTemplate } from './starter-templates/nightlyTreeTemplate';
import { buildPushChainTemplate } from './starter-templates/pushChainTemplate';
import type { StarterTemplateKey } from './starter-templates/types';
import { buildWebhookDedupeTemplate } from './starter-templates/webhookDedupeTemplate';

export { uid } from './starter-templates/uid';
export type { StarterTemplateKey } from './starter-templates/types';

export function buildStarterTemplate(
  tplKey: StarterTemplateKey,
  drives: DriveRecord[],
  tasks: SyncTask[]
): Partial<WorkflowDefinition> {
  const driveId = drives[0]?.drive_id || '';
  const taskId = tasks[0]?.id || '';
  if (tplKey === 'nightly_tree') {
    return buildNightlyTreeTemplate(driveId, taskId);
  }
  if (tplKey === 'webhook_dedupe') {
    return buildWebhookDedupeTemplate(driveId);
  }
  return buildPushChainTemplate(driveId);
}
