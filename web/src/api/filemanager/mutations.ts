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
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export const fileManagerMutationsApi = {
  fmMkdir: (
    payload: {
      medium: string;
      drive_id?: string;
      parent_path?: string;
      parent_id?: string;
      name: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<FmEntry>('/api/fm/mkdir', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  fmRename: (
    payload: { medium: string; drive_id?: string; item_id: string; new_name: string },
    opts?: ApiRequestOptions
  ) =>
    req<{ ok: boolean }>('/api/fm/rename', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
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
      ...pickRequestOptions(opts),
    }),
  fmBatchRenameExecute: (
    payload: {
      medium: string;
      drive_id?: string;
      items: FmBatchRenamePreviewRow[];
    },
    opts?: ApiRequestOptions
  ) =>
    req<FmOpResult>('/api/fm/batch-rename/execute', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  fmDelete: (
    payload: { medium: string; drive_id?: string; item_ids: string[] },
    opts?: ApiRequestOptions
  ) =>
    req<FmOpResult>('/api/fm/delete', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  fmCopy: (
    payload: {
      src_medium: string;
      src_drive_id?: string;
      item_ids: string[];
      dst_medium: string;
      dst_drive_id?: string;
      dst_path?: string;
      dst_folder_id?: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<FmOpResult>('/api/fm/copy', {
      method: 'POST',
      body: JSON.stringify({ ...payload, delete_source: false }),
      ...pickRequestOptions(opts),
    }),
  fmInspectMove: (payload: FmMoveInspectReq, opts?: ApiRequestOptions) =>
    req<FmMoveInspectResp>('/api/fm/move/inspect', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
  fmMove: (
    payload: {
      src_medium: string;
      src_drive_id?: string;
      item_ids: string[];
      dst_medium: string;
      dst_drive_id?: string;
      dst_path?: string;
      dst_folder_id?: string;
      migration?: FmMoveMigrationOpts;
    },
    opts?: ApiRequestOptions
  ) =>
    req<FmOpResult>('/api/fm/move', {
      method: 'POST',
      body: JSON.stringify({ ...payload, delete_source: true }),
      ...pickRequestOptions(opts),
    }),
};
