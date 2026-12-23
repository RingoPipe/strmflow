import type { FmPreviewResp } from '../../types/filemanager';
import { type ApiRequestOptions, req } from '../client';

interface FmItemQueryParams {
  medium: string;
  drive_id?: string;
  item_id: string;
}

function buildItemQuery(params: FmItemQueryParams) {
  const sp = new URLSearchParams({ medium: params.medium, item_id: params.item_id });
  if (params.drive_id) sp.set('drive_id', params.drive_id);
  return sp.toString();
}

export const fileManagerContentApi = {
  fmPreview: (params: FmItemQueryParams, opts?: ApiRequestOptions) =>
    req<FmPreviewResp>(`/api/fm/preview?${buildItemQuery(params)}`, { signal: opts?.signal }),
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
  fmRawUrl: (params: FmItemQueryParams) => `/api/fm/raw?${buildItemQuery(params)}`,
  fmDownloadUrl: (params: FmItemQueryParams) => `/api/fm/download?${buildItemQuery(params)}`,
};
