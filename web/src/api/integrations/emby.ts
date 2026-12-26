import type { EmbyServerConfig, EmbyTestResult, MediaServerType } from '../../types/config';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export type EmbyManualRefreshMode = 'scan_files' | 'refresh_metadata' | 'subtitles_only';
export type CloudMetaSyncPolicy = 'none' | 'missing_only' | 'overwrite';

export interface EmbyAuditRequest {
  library_id?: string;
  task_id?: string;
  check_302?: boolean;
  sample_limit?: number;
  timeout_ms?: number;
}

export interface AuditGhostItem {
  item_id: string;
  name: string;
  server_path: string;
  mapped_local_path: string;
}

export interface AuditUnindexedStrm {
  local_path: string;
  mapped_server_path: string;
  target_url?: string | null;
}

export interface AuditInvalidStrm {
  local_path: string;
  reason: string;
}

export type AuditProbeCategory = 'ok2xx3xx' | 'broken4xx5xx' | 'timeout_or_network_error' | string;

export interface AuditProbeSample {
  local_path: string;
  target_url: string;
  status?: number | null;
  category: AuditProbeCategory;
  error?: string | null;
}

export interface AuditProbeSummary {
  enabled: boolean;
  sample_limit: number;
  timeout_ms: number;
  sampled_count: number;
  ok_2xx_3xx: number;
  broken_4xx_5xx: number;
  timeout_or_network_error: number;
  aborted_due_to_429: boolean;
}

export interface EmbyAuditReport {
  server_id: string;
  server_name: string;
  server_type: MediaServerType;
  scanned_roots: string[];
  server_item_count: number;
  local_strm_count: number;
  ghost_server_items: AuditGhostItem[];
  unindexed_local_strms: AuditUnindexedStrm[];
  invalid_strm_files: AuditInvalidStrm[];
  probe_summary: AuditProbeSummary;
  dead_302_samples: AuditProbeSample[];
}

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
      ...pickRequestOptions(opts),
    }),
  auditEmbyServer: (serverId: string, payload: EmbyAuditRequest, opts?: ApiRequestOptions) =>
    req<EmbyAuditReport>(`/api/emby/${encodeURIComponent(serverId)}/audit`, {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  inspectEmbyForceRefresh: (targetPath: string, opts?: ApiRequestOptions) =>
    req<EmbyForceRefreshInspectResp>('/api/emby/force-refresh/inspect', {
      method: 'POST',
      body: JSON.stringify({ target_path: targetPath }),
      ...pickRequestOptions(opts),
    }),
  embyForceRefresh: (
    payload: {
      server_id?: string;
      target_path: string;
      refresh_mode?: EmbyManualRefreshMode;
      cloud_meta_sync?: CloudMetaSyncPolicy;
      replace_all_metadata: boolean;
      replace_all_images: boolean;
      sync_external_subtitles?: boolean;
      extract_missing_media_info?: boolean;
    },
    opts?: ApiRequestOptions
  ) =>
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
      ...pickRequestOptions(opts),
    }),
};
