import type { FileManagerRoot } from '../../types/config';
import type { FmListResp, FmSearchResp, FmStorageMedium } from '../../types/filemanager';
import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export const fileManagerBrowseApi = {
  fmListMedia: (opts?: ApiRequestOptions) =>
    req<FmStorageMedium[]>('/api/fm/media', pickRequestOptions(opts)),
  fmAddRoot: (name: string, path: string, opts?: ApiRequestOptions) =>
    req<FileManagerRoot>('/api/fm/roots', {
      method: 'POST',
      body: JSON.stringify({ name, path }),
      ...pickRequestOptions(opts),
    }),
  fmInitRoot: (path: string, opts?: ApiRequestOptions) =>
    req<{ ok: boolean; path: string }>('/api/fm/roots/init', {
      method: 'POST',
      body: JSON.stringify({ path }),
      ...pickRequestOptions(opts),
    }),
  fmDeleteRoot: (id: string, opts?: ApiRequestOptions) =>
    req<{ ok: boolean }>(`/api/fm/roots/${encodeURIComponent(id)}`, {
      method: 'DELETE',
      ...pickRequestOptions(opts),
    }),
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
    return req<FmListResp>(`/api/fm/list?${sp.toString()}`, pickRequestOptions(opts));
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
    if (typeof params.limit === 'number' && Number.isFinite(params.limit)) {
      const normalizedLimit = Math.trunc(params.limit);
      if (normalizedLimit > 0) {
        sp.set('limit', String(normalizedLimit));
      }
    }
    return req<FmSearchResp>(`/api/fm/search?${sp.toString()}`, pickRequestOptions(opts));
  },
};
