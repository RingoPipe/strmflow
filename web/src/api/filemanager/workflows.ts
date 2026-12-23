import type {
  FmCompareStrmResp,
  FmLocalOrganizeResp,
  FmOpResult,
  FmSyncSelectedReq,
  FmSyncSelectedResp,
} from '../../types/filemanager';
import { type ApiRequestOptions, req } from '../client';

function fmSync(payload: FmSyncSelectedReq) {
  return req<FmSyncSelectedResp>('/api/fm/sync', {
    method: 'POST',
    body: JSON.stringify(payload),
  });
}

export const fileManagerWorkflowApi = {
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
      signal: opts?.signal,
    }),
};
