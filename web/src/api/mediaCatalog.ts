import type {
  MediaCatalogEntryDetail,
  MediaCatalogListResp,
  MediaCatalogMigrateReq,
  MediaCatalogMigrateResp,
  MediaMigrationRule,
  MediaSeriesOverrideReq,
  MergeVersionsReq,
  MergeVersionsResp,
  RuleEvalReport,
} from '../types/mediaCatalog';
import { type ApiRequestOptions, pickRequestOptions, req } from './client';

export const mediaCatalogApi = {
  listEntries: (taskId: string, refresh = false, opts?: ApiRequestOptions) =>
    req<MediaCatalogListResp>(
      `/api/media-catalog/entries?task_id=${encodeURIComponent(taskId)}${refresh ? '&refresh=true' : ''}`,
      pickRequestOptions(opts)
    ),

  getEntryDetail: (taskId: string, folderId: string, refresh = false, opts?: ApiRequestOptions) =>
    req<MediaCatalogEntryDetail>(
      `/api/media-catalog/entry/${encodeURIComponent(taskId)}/${encodeURIComponent(folderId)}${refresh ? '?refresh=true' : ''}`,
      pickRequestOptions(opts)
    ),

  saveOverride: (payload: MediaSeriesOverrideReq, opts?: ApiRequestOptions) =>
    req<MediaCatalogEntryDetail>('/api/media-catalog/override', {
      method: 'PUT',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),

  migrate: (payload: MediaCatalogMigrateReq, opts?: ApiRequestOptions) =>
    req<MediaCatalogMigrateResp>('/api/media-catalog/migrate', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),

  mergeVersions: (payload: MergeVersionsReq, opts?: ApiRequestOptions) =>
    req<MergeVersionsResp>('/api/media-catalog/merge-versions', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),

  listRules: (opts?: ApiRequestOptions) =>
    req<MediaMigrationRule[]>('/api/media-catalog/rules', pickRequestOptions(opts)),

  createRule: (rule: Partial<MediaMigrationRule>, opts?: ApiRequestOptions) =>
    req<MediaMigrationRule>('/api/media-catalog/rules', {
      method: 'POST',
      body: JSON.stringify(rule),
      ...pickRequestOptions(opts),
    }),

  updateRule: (id: string, rule: MediaMigrationRule, opts?: ApiRequestOptions) =>
    req<MediaMigrationRule>(`/api/media-catalog/rules/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: JSON.stringify(rule),
      ...pickRequestOptions(opts),
    }),

  deleteRule: (id: string, opts?: ApiRequestOptions) =>
    req<{ deleted: boolean; id: string }>(`/api/media-catalog/rules/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      ...pickRequestOptions(opts),
    }),

  runRule: (id: string, dryRun = false, opts?: ApiRequestOptions) =>
    req<RuleEvalReport>(`/api/media-catalog/rules/${encodeURIComponent(id)}/run`, {
      method: 'POST',
      body: JSON.stringify({ dry_run: dryRun }),
      ...pickRequestOptions(opts),
    }),
};
