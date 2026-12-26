import { type ApiRequestOptions, pickRequestOptions, req } from '../client';

export type FmArchiveFormat = 'zip' | 'zip_store' | 'tar_gz' | 'tar';

export const FM_ARCHIVE_FORMATS: Array<{
  value: FmArchiveFormat;
  label: string;
  ext: string;
  hint: string;
}> = [
  {
    value: 'zip_store',
    label: 'ZIP 无压缩归档（推荐）',
    ext: '.zip',
    hint: '无压缩 · 显示大小 · 单线程',
  },
  {
    value: 'tar',
    label: 'TAR 原始归档',
    ext: '.tar',
    hint: '无压缩 · 显示大小 · 多线程/续传',
  },
  {
    value: 'zip',
    label: 'ZIP 标准压缩',
    ext: '.zip',
    hint: '按类型压缩 · 不显示大小 · 单线程',
  },
  {
    value: 'tar_gz',
    label: 'TAR.GZ 压缩归档',
    ext: '.tar.gz',
    hint: '全流压缩 · 不显示大小 · 单线程',
  },
];

export interface FmDownloadArchivePrepareResp {
  token: string;
  download_url: string;
  filename: string;
  format: FmArchiveFormat;
  file_count: number;
  total_bytes: number;
}

export const fileManagerArchiveApi = {
  fmPrepareArchive: (
    payload: {
      medium: string;
      drive_id?: string;
      item_ids: string[];
      format: FmArchiveFormat;
      archive_name?: string;
    },
    opts?: ApiRequestOptions
  ) =>
    req<FmDownloadArchivePrepareResp>('/api/fm/download-archive/prepare', {
      method: 'POST',
      body: JSON.stringify(payload),
      ...pickRequestOptions(opts),
    }),
};
