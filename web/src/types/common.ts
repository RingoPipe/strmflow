import type { EmbyLibraryBrief } from './config';
import type { SyncExecutionStats } from './tasks';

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

export interface OverviewResp {
  total_accounts: number;
  total_drives: number;
  total_indexed_nodes: number;
  total_tasks: number;
  enabled_tasks: number;
  active_watches: number;
  pending_approvals: number;
  today_completed_tasks: number;
  history_completed_tasks: number;
  uptime_seconds: number;
  uptime_display: string;
  recent_history: [string, SyncExecutionStats][];
  active_jobs?: ActiveJob[];
}

export interface MediaActivityRecord {
  id: number;
  created_at: string;
  task_id: string;
  task_name: string;
  action: 'added' | 'updated' | 'deleted' | 'folder_deleted' | 'spared' | string;
  media_title: string;
  episode_label: string;
  file_name: string;
  rel_path: string;
  file_size: number;
  meta_gc_count: number;
  poster_url?: string | null;
  emby_web_url?: string | null;
}

interface EmbyLibrarySummary {
  server_id: string;
  server_name: string;
  public_host: string;
  emby_server_uid: string;
  movie_count: number;
  series_count: number;
  episode_count: number;
  libraries: EmbyLibraryBrief[];
}

interface EmbyPosterItem {
  server_id: string;
  server_name: string;
  emby_server_uid: string;
  item_id: string;
  name: string;
  item_type: string;
  year?: number | null;
  rating?: number | null;
  child_count?: number | null;
  library_id: string;
  library_name: string;
  date_created: string;
  has_primary_image: boolean;
  poster_url?: string | null;
  emby_web_url?: string | null;
}

export interface DashboardMediaResp {
  emby_connected: boolean;
  emby_summaries: EmbyLibrarySummary[];
  latest_items: EmbyPosterItem[];
  recent_added: MediaActivityRecord[];
  recent_deleted: MediaActivityRecord[];
  today_added_count: number;
  today_deleted_count: number;
}

export type ModuleTabKey =
  | 'dashboard'
  | 'accounts'
  | 'drives'
  | 'files'
  | 'tasks'
  | 'workflows'
  | 'records'
  | 'storage'
  | 'emby'
  | 'notify'
  | 'settings'
  | 'logs';
