import type { WorkflowDefinition, WorkflowNodeRun, WorkflowRunRecord } from '../../types/workflows';
import { buildBlankWorkflowPayload } from './workflowEditorHelpers';

export const ASYNC_RUN_POLL_DELAYS_MS = [
  1000, 1500, 2000, 3000, 4000, 5000, 5000, 5000, 5000, 5000, 5000, 5000,
] as const;

export const JOB_POLL_DEBOUNCE_MS = 250;

export const UNSAVED_WORKFLOW_GUARD_OPTIONS = {
  label: '工作流编排',
  title: '离开工作流编排',
  message: '当前工作流有未保存修改，确认离开吗？',
  confirmLabel: '放弃修改并离开',
  cancelLabel: '取消',
} as const;

export function selectTargetWorkflow(
  list: WorkflowDefinition[],
  preferId: string | undefined,
  currentActiveId: string
): WorkflowDefinition | null {
  const preferredId = preferId || currentActiveId;
  return list.find((w) => w.id === preferredId) || list[0] || null;
}

export function selectActiveRun(
  runs: WorkflowRunRecord[],
  activeRunId: string
): WorkflowRunRecord | null {
  return runs.find((r) => r.id === activeRunId) || runs[0] || null;
}

export function buildNodeRunMap(
  activeRun: WorkflowRunRecord | null
): Record<string, WorkflowNodeRun> {
  const map: Record<string, WorkflowNodeRun> = {};
  if (activeRun) {
    for (const nr of activeRun.node_runs) {
      map[nr.node_id] = nr;
    }
  }
  return map;
}

export function buildCreateWorkflowRequest(
  template: Partial<WorkflowDefinition> | undefined,
  workflowCount: number
): Partial<WorkflowDefinition> {
  const payload = template || buildBlankWorkflowPayload(workflowCount);
  return {
    id: '',
    webhook_token: '',
    description: '',
    enabled: true,
    nodes: [],
    edges: [],
    ...payload,
  };
}

export function replaceWorkflowInList(
  workflows: WorkflowDefinition[],
  saved: WorkflowDefinition
): WorkflowDefinition[] {
  return workflows.map((w) => (w.id === saved.id ? saved : w));
}

export function formatRunCompletedNotice(
  workflowName: string,
  run: Pick<WorkflowRunRecord, 'status' | 'summary'>
): { type: 'success' | 'info'; message: string } {
  return {
    type: run.status === 'success' ? 'success' : 'info',
    message: `工作流「${workflowName}」运行完成：${run.summary}`,
  };
}
