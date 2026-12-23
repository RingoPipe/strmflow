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
import { type ApiRequestOptions, req } from './client';

export const mediaCatalogApi = {
  listEntries: (taskId: string, refresh = false, opts?: ApiRequestOptions) =>
    req<MediaCatalogListResp>(
      `/api/media-catalog/entries?task_id=${encodeURIComponent(taskId)}${refresh ? '&refresh=true' : ''}`,
      { signal: opts?.signal }
    ),

  getEntryDetail: (taskId: string, folderId: string, refresh = false, opts?: ApiRequestOptions) =>
    req<MediaCatalogEntryDetail>(
      `/api/media-catalog/entry/${encodeURIComponent(taskId)}/${encodeURIComponent(folderId)}${refresh ? '?refresh=true' : ''}`,
      { signal: opts?.signal }
    ),

  saveOverride: (payload: MediaSeriesOverrideReq) =>
    req<MediaCatalogEntryDetail>('/api/media-catalog/override', {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),

  migrate: (payload: MediaCatalogMigrateReq) =>
    req<MediaCatalogMigrateResp>('/api/media-catalog/migrate', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  mergeVersions: (payload: MergeVersionsReq) =>
    req<MergeVersionsResp>('/api/media-catalog/merge-versions', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),

  listRules: (opts?: ApiRequestOptions) =>
    req<MediaMigrationRule[]>('/api/media-catalog/rules', { signal: opts?.signal }),

  createRule: (rule: Partial<MediaMigrationRule>) =>
    req<MediaMigrationRule>('/api/media-catalog/rules', {
      method: 'POST',
      body: JSON.stringify(rule),
    }),

  updateRule: (id: string, rule: MediaMigrationRule) =>
    req<MediaMigrationRule>(`/api/media-catalog/rules/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: JSON.stringify(rule),
    }),

  deleteRule: (id: string) =>
    req<{ deleted: boolean; id: string }>(`/api/media-catalog/rules/${encodeURIComponent(id)}`, {
      method: 'DELETE',
    }),

  runRule: (id: string, dryRun = false) =>
    req<RuleEvalReport>(`/api/media-catalog/rules/${encodeURIComponent(id)}/run`, {
      method: 'POST',
      body: JSON.stringify({ dry_run: dryRun }),
    }),
};
