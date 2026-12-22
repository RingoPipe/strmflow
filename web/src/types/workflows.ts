type WorkflowErrorPolicy = 'stop' | 'continue';

export interface WorkflowNode {
  id: string;
  kind: string;
  label: string;
  x: number;
  y: number;
  // eslint-disable-next-line @typescript-eslint/no-explicit-any -- dynamic per-node workflow JSON config
  config: Record<string, any>;
  on_error: WorkflowErrorPolicy;
}

export interface WorkflowEdge {
  id: string;
  source: string;
  source_port: 'out' | 'true' | 'false' | string;
  target: string;
}

export interface WorkflowDefinition {
  id: string;
  name: string;
  description: string;
  enabled: boolean;
  webhook_token: string;
  nodes: WorkflowNode[];
  edges: WorkflowEdge[];
  created_at?: string;
  updated_at?: string;
  last_run_at?: string | null;
  last_status?: string;
}

export interface WorkflowNodeRun {
  node_id: string;
  label: string;
  kind: string;
  status: 'success' | 'failed' | 'skipped' | string;
  duration_ms: number;
  summary: string;
  error?: string | null;
  branch_taken?: string | null;
  strm_created: number;
  strm_deleted: number;
  changed_count: number;
}

export interface WorkflowRunRecord {
  id: string;
  workflow_id: string;
  workflow_name: string;
  trigger_source: string;
  status: 'success' | 'failed' | 'partial' | 'running' | 'interrupted' | 'cancelled' | string;
  started_at: string;
  duration_ms: number;
  node_runs: WorkflowNodeRun[];
  summary: string;
}
