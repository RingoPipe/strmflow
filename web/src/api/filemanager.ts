import type { FileManagerRoot } from '../types/config';
import type {
  FmBatchRenameItemInput,
  FmBatchRenamePreviewRow,
  FmBatchRenameRule,
  FmCompareStrmResp,
  FmEntry,
  FmListResp,
  FmLocalOrganizeResp,
  FmOpResult,
  FmPreviewResp,
  FmSearchResp,
  FmStorageMedium,
  FmSyncSelectedReq,
  FmSyncSelectedResp,
} from '../types/filemanager';
import { type ApiRequestOptions, req } from './client';

export type FmArchiveFormat = 'zip' | 'zip_store' | 'tar_gz' | 'tar';

export const FM_ARCHIVE_FORMATS: Array<{
  value: FmArchiveFormat;
  label: string;
  ext: string;
  hint: string;
}> = [
  { value: 'zip', label: 'ZIP 标准压缩', ext: '.zip', hint: '通用兼容，适合字幕/NFO/STRM' },
  {
    value: 'zip_store',
    label: 'ZIP 无压缩（极速）',
    ext: '.zip',
    hint: '零压缩开销，适合视频/图片',
  },
  { value: 'tar_gz', label: 'TAR.GZ 压缩归档', ext: '.tar.gz', hint: 'Linux / NAS 常用高压缩归档' },
  { value: 'tar', label: 'TAR 原始归档', ext: '.tar', hint: '流式极速归档，无压缩开销' },
];

export interface FmDownloadArchivePrepareResp {
  token: string;
  download_url: string;
  filename: string;
  format: FmArchiveFormat;
  file_count: number;
  total_bytes: number;
}

function fmSync(payload: FmSyncSelectedReq) {
  return req<FmSyncSelectedResp>('/api/fm/sync', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export const fileManagerApi = {
  fmListMedia: (opts?: ApiRequestOptions) =>
    req<FmStorageMedium[]>('/api/fm/media', { signal: opts?.signal }),
  fmAddRoot: (name: string, path: string) =>
    req<FileManagerRoot>('/api/fm/roots', {
      method: 'POST',
      body: JSON.stringify({ name, path }),
    }),
  fmInitRoot: (path: string) =>
    req<{ ok: boolean; path: string }>('/api/fm/roots/init', {
      method: 'POST',
      body: JSON.stringify({ path }),
    }),
  fmDeleteRoot: (id: string) =>
    req<{ ok: boolean }>(`/api/fm/roots/${encodeURIComponent(id)}`, { method: 'DELETE' }),
  fmList: (
    params: {
      medium: string;
      drive_id?: string;
      path?: string;
      folder_id?: string;
      live?: boolean;
    },
    opts?: ApiRequestOptions
  ) => {
    const sp = new URLSearchParams({ medium: params.medium });
    if (params.drive_id) sp.set('drive_id', params.drive_id);
    if (params.path) sp.set('path', params.path);
    if (params.folder_id) sp.set('folder_id', params.folder_id);
    if (params.live) sp.set('live', 'true');
    return req<FmListResp>(`/api/fm/list?${sp.toString()}`, { signal: opts?.signal });
  },
  fmSearch: (
    params: {
      medium: string;
      drive_id?: string;
      root_path?: string;
      q: string;
      kind?: string;
      limit?: number;
    },
    opts?: ApiRequestOptions
  ) => {
    const sp = new URLSearchParams({ medium: params.medium, q: params.q });
    if (params.drive_id) sp.set('drive_id', params.drive_id);
    if (params.root_path) sp.set('root_path', params.root_path);
    if (params.kind) sp.set('kind', params.kind);
    if (params.limit) sp.set('limit', String(params.limit));
    return req<FmSearchResp>(`/api/fm/search?${sp.toString()}`, { signal: opts?.signal });
  },
  fmMkdir: (payload: {
    medium: string;
    drive_id?: string;
    parent_path?: string;
    parent_id?: string;
    name: string;
  }) =>
    req<FmEntry>('/api/fm/mkdir', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmRename: (payload: { medium: string; drive_id?: string; item_id: string; new_name: string }) =>
    req<{ ok: boolean }>('/api/fm/rename', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmBatchRenamePreview: (payload: {
    medium: string;
    drive_id?: string;
    items: FmBatchRenameItemInput[];
    rule: FmBatchRenameRule;
  }) =>
    req<FmBatchRenamePreviewRow[]>('/api/fm/batch-rename/preview', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmBatchRenameExecute: (payload: {
    medium: string;
    drive_id?: string;
    items: FmBatchRenamePreviewRow[];
  }) =>
    req<FmOpResult>('/api/fm/batch-rename/execute', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmDelete: (payload: { medium: string; drive_id?: string; item_ids: string[] }) =>
    req<FmOpResult>('/api/fm/delete', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmCopy: (payload: {
    src_medium: string;
    src_drive_id?: string;
    item_ids: string[];
    dst_medium: string;
    dst_drive_id?: string;
    dst_path?: string;
    dst_folder_id?: string;
  }) =>
    req<FmOpResult>('/api/fm/copy', {
      method: 'POST',
      body: JSON.stringify({ ...payload, delete_source: false }),
    }),
  fmMove: (payload: {
    src_medium: string;
    src_drive_id?: string;
    item_ids: string[];
    dst_medium: string;
    dst_drive_id?: string;
    dst_path?: string;
    dst_folder_id?: string;
  }) =>
    req<FmOpResult>('/api/fm/move', {
      method: 'POST',
      body: JSON.stringify({ ...payload, delete_source: true }),
    }),
  fmPreview: (
    params: { medium: string; drive_id?: string; item_id: string },
    opts?: ApiRequestOptions
  ) => {
    const sp = new URLSearchParams({ medium: params.medium, item_id: params.item_id });
    if (params.drive_id) sp.set('drive_id', params.drive_id);
    return req<FmPreviewResp>(`/api/fm/preview?${sp.toString()}`, { signal: opts?.signal });
  },
  fmSaveContent: (payload: {
    medium: string;
    drive_id?: string;
    item_id: string;
    content: string;
  }) =>
    req<{ ok: boolean }>('/api/fm/file-content', {
      method: 'PUT',
      body: JSON.stringify(payload),
    }),
  fmRawUrl: (params: { medium: string; drive_id?: string; item_id: string }) => {
    const sp = new URLSearchParams({ medium: params.medium, item_id: params.item_id });
    if (params.drive_id) sp.set('drive_id', params.drive_id);
    return `/api/fm/raw?${sp.toString()}`;
  },
  fmDownloadUrl: (params: {
    medium: string;
    drive_id?: string;
    item_id: string;
    mode?: 'proxy' | 'direct';
  }) => {
    const sp = new URLSearchParams({ medium: params.medium, item_id: params.item_id });
    if (params.drive_id) sp.set('drive_id', params.drive_id);
    if (params.mode) sp.set('mode', params.mode);
    return `/api/fm/download?${sp.toString()}`;
  },
  fmDirectLink: (payload: { medium: string; drive_id?: string; item_id: string }) =>
    req<{ url: string; filename: string; expires_in_seconds: number }>('/api/fm/direct-link', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmPrepareArchive: (payload: {
    medium: string;
    drive_id?: string;
    item_ids: string[];
    format: FmArchiveFormat;
    archive_name?: string;
  }) =>
    req<FmDownloadArchivePrepareResp>('/api/fm/download-archive/prepare', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmSync,
  fmGenerateStrm: fmSync,
  fmCompareStrm: (payload: {
    drive_id: string;
    folder_id?: string;
    task_id?: string;
    local_strm_dir?: string;
  }) =>
    req<FmCompareStrmResp>('/api/fm/compare-strm', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmNotifyRefresh: (payload: {
    medium: string;
    drive_id?: string;
    paths: string[];
    refresh_rclone?: boolean;
    refresh_emby?: boolean;
  }) =>
    req<FmOpResult>('/api/fm/notify-refresh', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
  fmLocalOrganize: (payload: {
    root_path: string;
    dry_run: boolean;
    clean_empty_dirs: boolean;
    clean_orphan_metas: boolean;
    clean_zero_files: boolean;
  }) =>
    req<FmLocalOrganizeResp>('/api/fm/local-organize', {
      method: 'POST',
      body: JSON.stringify(payload),
    }),
};
