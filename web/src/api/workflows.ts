import type { WorkflowDefinition, WorkflowRunRecord } from '../types/workflows';
import { type ApiRequestOptions, req } from './client';

export const workflowsApi = {
  listWorkflows: (opts?: ApiRequestOptions) =>
    req<WorkflowDefinition[]>('/api/workflows', { signal: opts?.signal }),
  createWorkflow: (wf: Partial<WorkflowDefinition>) =>
    req<WorkflowDefinition>('/api/workflows', { method: 'POST', body: JSON.stringify(wf) }),
  updateWorkflow: (id: string, wf: WorkflowDefinition) =>
    req<WorkflowDefinition>(`/api/workflows/${id}`, { method: 'PUT', body: JSON.stringify(wf) }),
  rotateWorkflowToken: (id: string) =>
    req<WorkflowDefinition>(`/api/workflows/${id}/rotate-token`, { method: 'POST' }),
  deleteWorkflow: (id: string) => req(`/api/workflows/${id}`, { method: 'DELETE' }),
  runWorkflow: (
    id: string,
    entry_node_ids: string[] = [],
    payload: Record<string, unknown> = {},
    asyncMode = true
  ) =>
    req<WorkflowRunRecord>(`/api/workflows/${id}/run`, {
      method: 'POST',
      body: JSON.stringify({ entry_node_ids, payload, async: asyncMode }),
    }),
  listWorkflowRuns: (id: string, opts?: ApiRequestOptions) =>
    req<WorkflowRunRecord[]>(`/api/workflows/${id}/runs`, { signal: opts?.signal }),
};
