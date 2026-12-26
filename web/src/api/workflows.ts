import type { WorkflowDefinition, WorkflowRunRecord } from '../types/workflows';
import { type ApiRequestOptions, pickRequestOptions, req } from './client';

export const workflowsApi = {
  listWorkflows: (opts?: ApiRequestOptions) =>
    req<WorkflowDefinition[]>('/api/workflows', pickRequestOptions(opts)),
  createWorkflow: (wf: Partial<WorkflowDefinition>, opts?: ApiRequestOptions) =>
    req<WorkflowDefinition>('/api/workflows', {
      method: 'POST',
      body: JSON.stringify(wf),
      ...pickRequestOptions(opts),
    }),
  updateWorkflow: (id: string, wf: WorkflowDefinition, opts?: ApiRequestOptions) =>
    req<WorkflowDefinition>(`/api/workflows/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: JSON.stringify(wf),
      ...pickRequestOptions(opts),
    }),
  rotateWorkflowToken: (id: string, opts?: ApiRequestOptions) =>
    req<WorkflowDefinition>(`/api/workflows/${encodeURIComponent(id)}/rotate-token`, {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
  deleteWorkflow: (id: string, opts?: ApiRequestOptions) =>
    req(`/api/workflows/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      ...pickRequestOptions(opts),
    }),
  runWorkflow: (
    id: string,
    entry_node_ids: string[] = [],
    payload: Record<string, unknown> = {},
    asyncMode = true,
    opts?: ApiRequestOptions
  ) =>
    req<WorkflowRunRecord>(`/api/workflows/${encodeURIComponent(id)}/run`, {
      method: 'POST',
      body: JSON.stringify({ entry_node_ids, payload, async: asyncMode }),
      ...pickRequestOptions(opts),
    }),
  listWorkflowRuns: (id: string, opts?: ApiRequestOptions) =>
    req<WorkflowRunRecord[]>(
      `/api/workflows/${encodeURIComponent(id)}/runs`,
      pickRequestOptions(opts)
    ),
};
