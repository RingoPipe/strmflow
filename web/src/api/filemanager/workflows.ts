import type {
  FmCompareStrmResp,
  FmLocalOrganizeResp,
  FmOpResult,
  FmSyncSelectedReq,
  FmSyncSelectedResp,
} from '../../types/filemanager';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

function fmSync(payload: FmSyncSelectedReq, opts?: ApiRequestOptions) {
  return req<FmSyncSelectedResp>('/api/fm/sync', {
    method: 'POST',
    body: JSON.stringify(payload),
    ...pickRequestOptions(opts),
  });
}

export const fileManagerWorkflowApi = {
  fmSync,
  fmGenerateStrm: fmSync,
  fmCompareStrm: (
    payload: {
      drive_id: string;
      folder_id?: string;
      task_id?: string;
      local_strm_dir?: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<FmCompareStrmResp>('/api/fm/compare-strm', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  fmNotifyRefresh: (
    payload: {
      medium: string;
      drive_id?: string;
      paths: string[];
      refresh_rclone?: boolean;
      refresh_emby?: boolean;
    },
    opts?: ApiRequestOptions
  ) =>
    req<FmOpResult>('/api/fm/notify-refresh', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  fmLocalOrganize: (
    payload: {
      root_path: string;
      dry_run: boolean;
      clean_empty_dirs: boolean;
      clean_orphan_metas: boolean;
      clean_zero_files: boolean;
    },
    opts?: ApiRequestOptions
  ) =>
    req<FmLocalOrganizeResp>('/api/fm/local-organize', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
};
