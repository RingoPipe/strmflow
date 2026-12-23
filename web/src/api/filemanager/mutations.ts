import type {
  FmBatchRenameItemInput,
  FmBatchRenamePreviewRow,
  FmBatchRenameRule,
  FmEntry,
  FmMoveInspectReq,
  FmMoveInspectResp,
  FmMoveMigrationOpts,
  FmOpResult,
} from '../../types/filemanager';
import { type ApiRequestOptions, req } from '../client';

export const fileManagerMutationsApi = {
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
  fmBatchRenamePreview: (
    payload: {
      medium: string;
      drive_id?: string;
      items: FmBatchRenameItemInput[];
      rule: FmBatchRenameRule;
    },
    opts?: ApiRequestOptions
  ) =>
    req<FmBatchRenamePreviewRow[]>('/api/fm/batch-rename/preview', {
      method: 'POST',
      body: JSON.stringify(payload),
      signal: opts?.signal,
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
  fmInspectMove: (payload: FmMoveInspectReq, opts?: ApiRequestOptions) =>
    req<FmMoveInspectResp>('/api/fm/move/inspect', {
      method: 'POST',
      body: JSON.stringify(payload),
      signal: opts?.signal,
    }),
  fmMove: (payload: {
    src_medium: string;
    src_drive_id?: string;
    item_ids: string[];
    dst_medium: string;
    dst_drive_id?: string;
    dst_path?: string;
    dst_folder_id?: string;
    migration?: FmMoveMigrationOpts;
  }) =>
    req<FmOpResult>('/api/fm/move', {
      method: 'POST',
      body: JSON.stringify({ ...payload, delete_source: true }),
    }),
};
