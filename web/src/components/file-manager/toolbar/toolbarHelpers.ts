import type { FmListResp, FmStorageMedium } from '../../../types';

export interface KindFilterOption {
  value: string;
  label: string;
}

export const KIND_FILTER_OPTIONS: readonly KindFilterOption[] = [
  { value: 'all', label: '全部类型' },
  { value: 'dir', label: '文件夹' },
  { value: 'video', label: '视频' },
  { value: 'strm', label: 'STRM' },
  { value: 'subtitle', label: '字幕' },
  { value: 'image', label: '图片' },
  { value: 'text', label: '文本/NFO' },
];

export function formatMediumOptionLabel(
  medium: Pick<FmStorageMedium, 'label' | 'subtitle' | 'read_only'>,
  includeReadOnlyTag = false
): string {
  const readOnlySuffix = includeReadOnlyTag && medium.read_only ? ' [只读]' : '';
  return `${medium.label} (${medium.subtitle})${readOnlySuffix}`;
}

export function buildBreadcrumbTargetKey(breadcrumb: { id: string; path: string }): string {
  return `bc:${breadcrumb.id}:${breadcrumb.path}`;
}

export function getSearchFieldConfig(
  searchMode: 'local' | 'global',
  isGdrive: boolean
): { label: string; placeholder: string } {
  if (searchMode === 'global') {
    return {
      label: '全局搜索文件',
      placeholder: isGdrive ? '按回车秒搜全盘目录树...' : '按回车递归搜索当前目录...',
    };
  }
  return {
    label: '过滤当前目录',
    placeholder: '过滤当前目录...',
  };
}

export interface GdriveAccountSummary {
  accountEmail: string;
  accountName: string;
  readStreamSummary: string;
  writeStreamSummary: string;
}

export function resolveGdriveAccountSummary(
  activeMedium: FmStorageMedium,
  listing: FmListResp | null,
  readOnly: boolean
): GdriveAccountSummary {
  return {
    accountEmail: listing?.account_email || activeMedium.account_email || '',
    accountName: listing?.account_name || activeMedium.account_name || '未绑定',
    readStreamSummary:
      listing?.read_stream_summary || activeMedium.read_stream_summary || '读流：单账号',
    writeStreamSummary:
      listing?.write_stream_summary ||
      activeMedium.write_stream_summary ||
      (readOnly ? '只读锁定' : '可写'),
  };
}

export function formatGlobalSearchSummary(
  query: string,
  count: number,
  truncated: boolean
): string {
  return `全局搜索「${query}」找到 ${count} 项${truncated ? '（仅展示前 200 项）' : ''}`;
}
