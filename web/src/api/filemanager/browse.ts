import type { FileManagerRoot } from '../../types/config';
import type { FmListResp, FmSearchResp, FmStorageMedium } from '../../types/filemanager';
import { type ApiRequestOptions, req } from '../client';

export const fileManagerBrowseApi = {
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
};
