import type { ActiveJob } from './common';
import type { EmbyLibraryBrief } from './config';
import type { SyncExecutionStats } from './tasks';

export interface MountProbeStatus {
  rule_id: string;
  rule_name: string;
  healthy: boolean;
  error?: string | null;
  checked_at: string;
}

export interface WatchHealthSummary {
  drive_id: string;
  drive_name: string;
  status: 'expired' | 'expiring_soon' | 'renewal_failed' | 'non_https_skipped' | string;
  expires_at?: number | null;
  remaining_hours?: number | null;
  error?: string | null;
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
  failed_mounts?: MountProbeStatus[];
  watch_alerts?: WatchHealthSummary[];
  recent_failed_workflows?: number;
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
  release_summary?: string | null;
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
  release_summary?: string | null;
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
