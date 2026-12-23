export interface PathRule {
  from_prefix: string;
  to_prefix: string;
}

export interface RegexMappingRule {
  regex: string;
  replacement: string;
}

export interface ActiveJob {
  id: string;
  kind: 'task_sync' | 'tree_pull' | 'drive_inc' | 'drive_dedupe' | string;
  target_id: string;
  target_name: string;
  action_label: string;
  phase: string;
  processed: number;
  total?: number | null;
  started_at: string;
  elapsed_seconds?: number;
  state?: 'running' | 'paused' | 'cancelling' | string;
  can_pause?: boolean;
  can_cancel?: boolean;
}

export type ModuleTabKey =
  | 'dashboard'
  | 'accounts'
  | 'drives'
  | 'files'
  | 'media-migrate'
  | 'tasks'
  | 'workflows'
  | 'records'
  | 'storage'
  | 'emby'
  | 'notify'
  | 'settings'
  | 'logs';
