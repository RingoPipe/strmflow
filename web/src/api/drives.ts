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
import { type ApiRequestOptions, req } from './client';

export const drivesApi = {
  listDrives: (opts?: ApiRequestOptions) =>
    req<DriveRecord[]>('/api/drives', { signal: opts?.signal }),
  saveDrive: (d: {
    drive_id: string;
    account_id?: string;
    watch_account_id?: string;
    pool_id?: string;
    drive_name: string;
    remark?: string;
    is_team_drive?: boolean;
    provider_type?: CloudProviderType;
    provider_config_json?: string;
  }) => req<DriveRecord>('/api/drives', { method: 'POST', body: JSON.stringify(d) }),
  testSource: (payload: {
    provider_type: CloudProviderType;
    provider_config_json: string;
    drive_id?: string;
  }) =>
    req<SourceTestResult>('/api/drives/test-source', {
      method: 'POST',
      body: JSON.stringify(payload),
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
    }
  ) =>
    req<{ drive: DriveRecord; notice?: string | null }>(`/api/drives/${id}`, {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),
  deleteDrive: (id: string) => req(`/api/drives/${id}`, { method: 'DELETE' }),
  pullTree: (
    id: string,
    opts?: boolean | { recalibrate?: boolean; continueCalibrate?: boolean }
  ) => {
    const recalibrate = typeof opts === 'boolean' ? opts : Boolean(opts?.recalibrate);
    const continueCalibrate =
      typeof opts === 'object' && opts !== null ? Boolean(opts.continueCalibrate) : false;
    const sp = new URLSearchParams();
    if (recalibrate) sp.set('recalibrate', 'true');
    if (continueCalibrate && !recalibrate) sp.set('continue_calibrate', 'true');
    const qs = sp.toString();
    return req<{ started: boolean; message: string }>(
      `/api/drives/${id}/pull-tree${qs ? `?${qs}` : ''}`,
      {
        method: 'POST',
      }
    );
  },
  runDriveIncremental: (id: string, dryRun = false) =>
    req<SyncExecutionStats[]>(`/api/drives/${id}/incremental?dry_run=${dryRun}`, {
      method: 'POST',
    }),
  registerWatch: (id: string) => req<DriveRecord>(`/api/drives/${id}/watch`, { method: 'POST' }),
  stopWatch: (id: string) => req<DriveRecord>(`/api/drives/${id}/watch`, { method: 'DELETE' }),
  browseTree: (driveId: string, parentId = '', opts?: ApiRequestOptions) =>
    req<{ parent_id: string; current_path: string; items: CloudNode[] }>(
      `/api/drives/${driveId}/browse?parent_id=${encodeURIComponent(parentId)}`,
      { signal: opts?.signal }
    ),
  inspectDuplicates: (driveId: string, opts?: ApiRequestOptions) =>
    req<DriveDuplicatesSummary>(`/api/drives/${driveId}/duplicates`, { signal: opts?.signal }),
  runDriveDedupe: (driveId: string, opts: DriveDedupeOptions) =>
    req<DriveDedupeReport>(`/api/drives/${driveId}/dedupe`, {
      method: 'POST',
      body: JSON.stringify(opts),
    }),
  startDriveDedupe: (driveId: string, opts: DriveDedupeOptions) =>
    req<{ started: boolean; message: string }>(`/api/drives/${driveId}/dedupe/start`, {
      method: 'POST',
      body: JSON.stringify({ ...opts, dry_run: false }),
    }),
  importBenchDb: (sqlite_path: string, account_id: string) =>
    req<{ drives_imported: number; nodes_imported: number }>('/api/drives/import-bench-db', {
      method: 'POST',
      body: JSON.stringify({ sqlite_path, account_id }),
    }),
};
