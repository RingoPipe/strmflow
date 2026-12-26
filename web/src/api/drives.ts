import type {
  CloudNode,
  CloudProviderType,
  DriveDedupeOptions,
  DriveDedupeReport,
  DriveDuplicatesSummary,
  DriveRecord,
  SourceTestResult,
} from '../types/drives';
import type { SyncExecutionStats } from '../types/tasks';
import { type ApiRequestOptions, pickRequestOptions, req } from './client';

export const drivesApi = {
  listDrives: (opts?: ApiRequestOptions) =>
    req<DriveRecord[]>('/api/drives', pickRequestOptions(opts)),
  saveDrive: (
    d: {
      drive_id: string;
      account_id?: string;
      watch_account_id?: string;
      pool_id?: string;
      drive_name: string;
      remark?: string;
      is_team_drive?: boolean;
      provider_type?: CloudProviderType;
      provider_config_json?: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<DriveRecord>('/api/drives', {
      method: 'POST',
      body: JSON.stringify(d),
      ...pickRequestOptions(opts),
    }),
  testSource: (
    payload: {
      provider_type: CloudProviderType;
      provider_config_json: string;
      drive_id?: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<SourceTestResult>('/api/drives/test-source', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  updateDrive: (
    id: string,
    payload: {
      account_id?: string;
      watch_account_id?: string;
      pool_id?: string;
      pull_concurrency_mode?: 'auto' | 'manual';
      pull_concurrency?: number;
      pull_stream_cap?: number;
      drive_name?: string;
      remark: string;
      provider_type?: CloudProviderType;
      provider_config_json?: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<{ drive: DriveRecord; notice?: string | null }>(`/api/drives/${encodeURIComponent(id)}`, {
      method: 'PUT',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  deleteDrive: (id: string, opts?: ApiRequestOptions) =>
    req(`/api/drives/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      ...pickRequestOptions(opts),
    }),
  pullTree: (
    id: string,
    opts?: boolean | (ApiRequestOptions & { recalibrate?: boolean; continueCalibrate?: boolean })
  ) => {
    const objOpts = typeof opts === 'object' && opts !== null ? opts : undefined;
    const recalibrate = typeof opts === 'boolean' ? opts : Boolean(objOpts?.recalibrate);
    const continueCalibrate = Boolean(objOpts?.continueCalibrate);
    const sp = new URLSearchParams();
    if (recalibrate) sp.set('recalibrate', 'true');
    if (continueCalibrate && !recalibrate) sp.set('continue_calibrate', 'true');
    const qs = sp.toString();
    return req<{ started: boolean; message: string }>(
      `/api/drives/${encodeURIComponent(id)}/pull-tree${qs ? `?${qs}` : ''}`,
      {
        method: 'POST',
        ...pickRequestOptions(objOpts),
      }
    );
  },
  runDriveIncremental: (id: string, dryRun = false, opts?: ApiRequestOptions) =>
    req<SyncExecutionStats[]>(
      `/api/drives/${encodeURIComponent(id)}/incremental?dry_run=${Boolean(dryRun)}`,
      {
        method: 'POST',
        ...pickRequestOptions(opts),
      }
    ),
  registerWatch: (id: string, opts?: ApiRequestOptions) =>
    req<DriveRecord>(`/api/drives/${encodeURIComponent(id)}/watch`, {
      method: 'POST',
      ...pickRequestOptions(opts),
    }),
  stopWatch: (id: string, opts?: ApiRequestOptions) =>
    req<DriveRecord>(`/api/drives/${encodeURIComponent(id)}/watch`, {
      method: 'DELETE',
      ...pickRequestOptions(opts),
    }),
  browseTree: (driveId: string, parentId = '', opts?: ApiRequestOptions) =>
    req<{ parent_id: string; current_path: string; items: CloudNode[] }>(
      `/api/drives/${encodeURIComponent(driveId)}/browse?parent_id=${encodeURIComponent(parentId)}`,
      pickRequestOptions(opts)
    ),
  inspectDuplicates: (driveId: string, opts?: ApiRequestOptions) =>
    req<DriveDuplicatesSummary>(
      `/api/drives/${encodeURIComponent(driveId)}/duplicates`,
      pickRequestOptions(opts)
    ),
  runDriveDedupe: (driveId: string, opts: DriveDedupeOptions, reqOpts?: ApiRequestOptions) =>
    req<DriveDedupeReport>(`/api/drives/${encodeURIComponent(driveId)}/dedupe`, {
      method: 'POST',
      body: JSON.stringify(opts),
      ...pickRequestOptions(reqOpts),
    }),
  startDriveDedupe: (driveId: string, opts: DriveDedupeOptions, reqOpts?: ApiRequestOptions) =>
    req<{ started: boolean; message: string }>(
      `/api/drives/${encodeURIComponent(driveId)}/dedupe/start`,
      {
        method: 'POST',
        body: JSON.stringify({ ...opts, dry_run: false }),
        ...pickRequestOptions(reqOpts),
      }
    ),
  importBenchDb: (sqlite_path: string, account_id: string, opts?: ApiRequestOptions) =>
    req<{ drives_imported: number; nodes_imported: number }>('/api/drives/import-bench-db', {
      method: 'POST',
      body: JSON.stringify({ sqlite_path, account_id }),
      ...pickRequestOptions(opts),
    }),
};
