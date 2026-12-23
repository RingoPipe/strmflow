import type {
  CloudMetaSyncPolicy,
  EmbyForceRefreshInspectResp,
  EmbyManualRefreshMode,
} from '../../api/integrations';
import type { EmbyServerConfig } from '../../types/config';
import type { SegmentedOption } from '../ui/SegmentedControl';

export interface EmbyForceRefreshForm {
  forceServerId: string;
  forcePath: string;
  forcePathError?: string;
  refreshMode: EmbyManualRefreshMode;
  cloudMetaSync: CloudMetaSyncPolicy;
  inspectResult: EmbyForceRefreshInspectResp | null;
  inspectLoading: boolean;
  inspectError: string;
  replaceAllMeta: boolean;
  replaceAllImages: boolean;
  syncExternalSubtitles: boolean;
  extractMissingMediaInfo: boolean;
}

export interface EmbyForceRefreshActions {
  onChangeServerId: (value: string) => void;
  onChangePath: (value: string) => void;
  onChangeRefreshMode: (value: EmbyManualRefreshMode) => void;
  onChangeCloudMetaSync: (value: CloudMetaSyncPolicy) => void;
  onChangeReplaceAllMeta: (value: boolean) => void;
  onChangeReplaceAllImages: (value: boolean) => void;
  onChangeSyncExternalSubtitles: (value: boolean) => void;
  onChangeExtractMissingMediaInfo: (value: boolean) => void;
  onForceRefresh: () => Promise<void>;
}

export const REFRESH_MODE_OPTIONS: ReadonlyArray<SegmentedOption<EmbyManualRefreshMode>> = [
  { value: 'scan_files', label: '扫描媒体库文件' },
  { value: 'refresh_metadata', label: '刷新元数据' },
  { value: 'subtitles_only', label: '仅神医同步' },
];

export const REFRESH_MODE_DESCRIPTIONS: Record<EmbyManualRefreshMode, string> = {
  scan_files:
    '仅让 Emby 扫描并激活该目录下已同步的本地文件与已有元数据/图片（Default 模式），不触发联网重刮。',
  refresh_metadata:
    '调用 Emby 原生「刷新元数据」接口（FullRefresh），按下方模式搜索缺少的元数据或替换现有元数据与图像。',
  subtitles_only:
    '跳过 Emby 原生扫描与元数据刷新，仅执行下方神医精准同步，不改动现有元数据与海报。',
};

export const CLOUD_META_SYNC_DESCRIPTIONS: Record<CloudMetaSyncPolicy, string> = {
  none: '跳过网盘元数据拉取，直接执行下方 Emby 刷新动作。',
  missing_only:
    '先从对应网盘仅拉取本地缺失的元数据与图片（保留本地已有文件），再执行下方 Emby 刷新。',
  overwrite:
    '先从对应网盘拉取全部缺失与内容差异的元数据/图片并覆盖本地旧文件（已一致文件自动跳过），再执行下方 Emby 刷新。',
};

export function isSelectedServerDisabled(
  servers: readonly Pick<EmbyServerConfig, 'id' | 'enabled'>[],
  forceServerId: string
): boolean {
  if (!forceServerId) return false;
  const selectedServer = servers.find((s) => s.id === forceServerId);
  return Boolean(selectedServer && !selectedServer.enabled);
}

export function formatEmbyServerOptionLabel(
  server: Pick<EmbyServerConfig, 'name' | 'host' | 'enabled'>
): string {
  return `${server.name} (${server.host})${server.enabled ? '' : '（已禁用）'}`;
}

export function buildCloudMetaSyncOptions(
  inspectResult: Pick<
    EmbyForceRefreshInspectResp,
    'missing_local_count' | 'diff_local_count'
  > | null
): ReadonlyArray<SegmentedOption<CloudMetaSyncPolicy>> {
  const missingCount = inspectResult?.missing_local_count ?? 0;
  const overwriteCount =
    (inspectResult?.missing_local_count ?? 0) + (inspectResult?.diff_local_count ?? 0);
  return [
    { value: 'none', label: '不拉取' },
    {
      value: 'missing_only',
      label: '仅拉取缺失',
      badge: missingCount > 0 ? missingCount : undefined,
    },
    {
      value: 'overwrite',
      label: '拉取并覆盖',
      badge: overwriteCount > 0 ? overwriteCount : undefined,
    },
  ];
}

export function hasCloudMetaOverwriteConflict(
  cloudMetaSync: CloudMetaSyncPolicy,
  refreshMode: EmbyManualRefreshMode,
  replaceAllMeta: boolean,
  replaceAllImages: boolean
): boolean {
  return (
    cloudMetaSync !== 'none' &&
    refreshMode === 'refresh_metadata' &&
    (replaceAllMeta || replaceAllImages)
  );
}

export function isCloudMetaPullUnavailable(
  inspectResult: Pick<EmbyForceRefreshInspectResp, 'can_pull_cloud_meta'> | null
): boolean {
  return Boolean(inspectResult && !inspectResult.can_pull_cloud_meta);
}

export function resolveCloudMetaSyncDescription(
  inspectResult: Pick<EmbyForceRefreshInspectResp, 'can_pull_cloud_meta' | 'reason'> | null,
  cloudMetaSync: CloudMetaSyncPolicy
): string {
  if (isCloudMetaPullUnavailable(inspectResult) && inspectResult?.reason) {
    return inspectResult.reason;
  }
  return CLOUD_META_SYNC_DESCRIPTIONS[cloudMetaSync];
}

export function isForceRefreshFailureLog(line: string): boolean {
  return line.includes('刷新失败') || line.includes('拉取失败');
}
