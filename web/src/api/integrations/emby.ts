import type { EmbyServerConfig, EmbyTestResult } from '../../types/config';
import { type ApiRequestOptions, req } from '../client';

export type EmbyManualRefreshMode = 'scan_files' | 'refresh_metadata' | 'subtitles_only';
export type CloudMetaSyncPolicy = 'none' | 'missing_only' | 'overwrite';

export interface EmbyForceRefreshMatchedTask {
  task_id: string;
  task_name: string;
  drive_id: string;
  drive_name: string;
  cloud_dir_path: string;
  local_dir_path: string;
  conflict_policy: string;
  download_missing_meta: boolean;
}

export interface EmbyForceRefreshInspectResp {
  resolved_path: string;
  rewritten_from?: string | null;
  matched_task?: EmbyForceRefreshMatchedTask | null;
  cloud_meta_count: number;
  missing_local_count: number;
  diff_local_count: number;
  synced_identical_count: number;
  oversized_count: number;
  sample_missing_names: string[];
  sample_diff_names: string[];
  can_pull_cloud_meta: boolean;
  reason?: string | null;
}

export const embyIntegrationsApi = {
  testEmbyServer: (srv: EmbyServerConfig, opts?: ApiRequestOptions) =>
    req<EmbyTestResult>('/api/emby/test', {
      method: 'POST',
      body: JSON.stringify(srv),
      signal: opts?.signal,
    }),
  inspectEmbyForceRefresh: (targetPath: string, opts?: ApiRequestOptions) =>
    req<EmbyForceRefreshInspectResp>('/api/emby/force-refresh/inspect', {
      method: 'POST',
      body: JSON.stringify({ target_path: targetPath }),
      signal: opts?.signal,
    }),
  embyForceRefresh: (payload: {
    server_id?: string;
    target_path: string;
    refresh_mode?: EmbyManualRefreshMode;
    cloud_meta_sync?: CloudMetaSyncPolicy;
    replace_all_metadata: boolean;
    replace_all_images: boolean;
    sync_external_subtitles?: boolean;
    extract_missing_media_info?: boolean;
  }) =>
    req<{
      results: string[];
      resolved_path?: string;
      rewritten_from?: string | null;
      meta_downloaded?: number;
      failed_count?: number;
      partial_failure?: boolean;
    }>('/api/emby/force-refresh', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
};
