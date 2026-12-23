import { useState } from 'react';
import { FolderOpen, RefreshCw } from 'lucide-react';
import type {
  CloudMetaSyncPolicy,
  EmbyForceRefreshInspectResp,
  EmbyManualRefreshMode,
} from '../../api/integrations';
import type { EmbyServerConfig } from '../../types/config';
import { AlertBanner } from '../ui/AlertBanner';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { LazyModalPresence } from '../ui/LazyModalPresence';
import { Panel } from '../ui/Layout';
import { SegmentedControl, type SegmentedOption } from '../ui/SegmentedControl';
import { LiveStatus } from '../ui/Status';
import { btnPrimaryCls, btnSecondaryCls, inputCls, selectCls } from '../ui/styles';
import { EmbyMetaInspectBanner } from './EmbyMetaInspectBanner';
import { EmbyRefreshPathPickerModal } from './EmbyRefreshPathPickerModal';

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

const REFRESH_MODE_OPTIONS: ReadonlyArray<SegmentedOption<EmbyManualRefreshMode>> = [
  { value: 'scan_files', label: '扫描媒体库文件' },
  { value: 'refresh_metadata', label: '刷新元数据' },
  { value: 'subtitles_only', label: '仅神医同步' },
];

const REFRESH_MODE_DESCRIPTIONS: Record<EmbyManualRefreshMode, string> = {
  scan_files:
    '仅让 Emby 扫描并激活该目录下已同步的本地文件与已有元数据/图片（Default 模式），不触发联网重刮。',
  refresh_metadata:
    '调用 Emby 原生「刷新元数据」接口（FullRefresh），按下方模式搜索缺少的元数据或替换现有元数据与图像。',
  subtitles_only:
    '跳过 Emby 原生扫描与元数据刷新，仅执行下方神医精准同步，不改动现有元数据与海报。',
};

const CLOUD_META_SYNC_DESCRIPTIONS: Record<CloudMetaSyncPolicy, string> = {
  none: '跳过网盘元数据拉取，直接执行下方 Emby 刷新动作。',
  missing_only:
    '先从对应网盘仅拉取本地缺失的元数据与图片（保留本地已有文件），再执行下方 Emby 刷新。',
  overwrite:
    '先从对应网盘拉取全部缺失与内容差异的元数据/图片并覆盖本地旧文件（已一致文件自动跳过），再执行下方 Emby 刷新。',
};

interface EmbyForceRefreshTabProps {
  servers: EmbyServerConfig[];
  form: EmbyForceRefreshForm;
  forcing: boolean;
  forceLogs: string[];
  actions: EmbyForceRefreshActions;
}

export function EmbyForceRefreshTab({
  servers,
  form,
  forcing,
  forceLogs,
  actions,
}: EmbyForceRefreshTabProps) {
  const [pickerOpen, setPickerOpen] = useState(false);
  const {
    forceServerId,
    forcePath,
    forcePathError,
    refreshMode,
    cloudMetaSync,
    inspectResult,
    inspectLoading,
    inspectError,
    replaceAllMeta,
    replaceAllImages,
    syncExternalSubtitles,
    extractMissingMediaInfo,
  } = form;
  const {
    onChangeServerId,
    onChangePath,
    onChangeRefreshMode,
    onChangeCloudMetaSync,
    onChangeReplaceAllMeta,
    onChangeReplaceAllImages,
    onChangeSyncExternalSubtitles,
    onChangeExtractMissingMediaInfo,
    onForceRefresh,
  } = actions;
  const selectedServer = forceServerId ? servers.find((s) => s.id === forceServerId) : undefined;
  const selectedServerDisabled = Boolean(selectedServer && !selectedServer.enabled);
  const missingCount = inspectResult?.missing_local_count ?? 0;
  const overwriteCount =
    (inspectResult?.missing_local_count ?? 0) + (inspectResult?.diff_local_count ?? 0);
  const cloudMetaOptions: ReadonlyArray<SegmentedOption<CloudMetaSyncPolicy>> = [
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
  const hasPullOverwriteConflict =
    cloudMetaSync !== 'none' &&
    refreshMode === 'refresh_metadata' &&
    (replaceAllMeta || replaceAllImages);
  const pullUnavailable = Boolean(inspectResult && !inspectResult.can_pull_cloud_meta);

  return (
    <Panel title="指定路径强制刷新">
      <div className="relative max-w-2xl space-y-1">
        <FormRow
          label="目标服务器"
          error={
            selectedServerDisabled ? '该服务器已禁用，请先启用或选择其他目标服务器' : undefined
          }
        >
          <FieldSelect
            value={forceServerId}
            onChange={(e) => onChangeServerId(e.target.value)}
            className={selectCls}
          >
            <option value="">全部已启用服务器</option>
            {servers.map((s) => (
              <option key={s.id} value={s.id} disabled={!s.enabled}>
                {s.name} ({s.host}){s.enabled ? '' : '（已禁用）'}
              </option>
            ))}
          </FieldSelect>
        </FormRow>
        <FormRow
          label="目录或文件路径"
          required
          error={forcePathError}
          tip="兼容本地 STRM、STRM 内部挂载地址（如 /mnt/media/...）、云端路径/直链、外挂字幕文件、剧集/季目录及 Emby 容器路径"
          extra="支持直接粘贴路径或点击右侧「选择目录」浏览本地 STRM / 网盘文件夹，系统会自动探测网盘与本地的元数据差异。"
        >
          <div className="space-y-2">
            <div className="flex items-center gap-2">
              <FieldInput
                value={forcePath}
                onChange={(e) => onChangePath(e.target.value)}
                placeholder="/media/strm/动漫/葬送的芙莉莲"
                className={`${inputCls} font-mono text-xs flex-1 min-w-0`}
              />
              <button
                type="button"
                onClick={() => setPickerOpen(true)}
                className={`${btnSecondaryCls} shrink-0`}
              >
                <FolderOpen className="h-3.5 w-3.5" aria-hidden="true" />
                选择目录
              </button>
            </div>
            {forcePath.trim() && (
              <EmbyMetaInspectBanner
                inspect={inspectResult}
                loading={inspectLoading}
                error={inspectError}
              />
            )}
          </div>
        </FormRow>
        <FormRow
          label="网盘元数据预拉取"
          group
          extra={
            pullUnavailable && inspectResult?.reason
              ? inspectResult.reason
              : CLOUD_META_SYNC_DESCRIPTIONS[cloudMetaSync]
          }
        >
          <div className="space-y-2 pt-0.5">
            <div className={pullUnavailable ? 'opacity-60 pointer-events-none' : undefined}>
              <SegmentedControl
                ariaLabel="网盘元数据预拉取策略"
                value={pullUnavailable ? 'none' : cloudMetaSync}
                onChange={onChangeCloudMetaSync}
                options={cloudMetaOptions}
                className="flex-wrap"
              />
            </div>
            {hasPullOverwriteConflict && (
              <AlertBanner variant="warning" compact>
                已启用「网盘元数据预拉取」，下方开启 Emby
                覆盖刷新可能会再次覆盖刚拉取的本地文件，建议搭配「扫描媒体库文件」使用。
              </AlertBanner>
            )}
          </div>
        </FormRow>
        <FormRow label="刷新方式" group extra={REFRESH_MODE_DESCRIPTIONS[refreshMode]}>
          <div className="pt-0.5">
            <SegmentedControl
              ariaLabel="Emby 刷新方式"
              value={refreshMode}
              onChange={onChangeRefreshMode}
              options={REFRESH_MODE_OPTIONS}
              className="flex-wrap"
            />
          </div>
        </FormRow>
        {refreshMode === 'refresh_metadata' && (
          <FormRow
            label="元数据刷新选项"
            group
            extra="与 Emby 原生「刷新元数据」弹窗一致；仅在需要删除并重新下载图像时再开启「替换现有图像」。"
          >
            <div className="space-y-3 pt-0.5">
              <FieldSelect
                aria-label="元数据刷新模式"
                value={replaceAllMeta ? 'replace_all' : 'search_missing'}
                onChange={(e) => onChangeReplaceAllMeta(e.target.value === 'replace_all')}
                className={selectCls}
              >
                <option value="search_missing">搜索缺少的元数据</option>
                <option value="replace_all">替换所有元数据</option>
              </FieldSelect>
              <div className="flex flex-wrap gap-x-6 gap-y-2.5">
                <Switch
                  checked={replaceAllImages}
                  onChange={onChangeReplaceAllImages}
                  label="替换现有图像 (ReplaceAllImages)"
                />
              </div>
            </div>
          </FormRow>
        )}
        <FormRow
          label="神医精准同步"
          tip="基于 StrmAssistant SyncMediaInfo 接口，仅针对目标单集或目录内剧集生效，绝不触发全库扫描、片头声纹或 .bif 缩略图"
          extra="可叠加在「扫描媒体库文件」或「刷新元数据」之后执行；切换到「仅神医同步」时可单独刷新外挂字幕而不改动元数据与海报。"
          group
        >
          <div className="flex flex-wrap gap-x-6 gap-y-2.5 pt-1">
            <Switch
              checked={syncExternalSubtitles}
              onChange={onChangeSyncExternalSubtitles}
              label="同步外挂字幕 (神医 SyncMediaInfo，0 ffprobe)"
            />
            <Switch
              checked={extractMissingMediaInfo}
              onChange={onChangeExtractMissingMediaInfo}
              label="顺带提取缺失的媒体信息 (触发单集 ffprobe)"
            />
          </div>
        </FormRow>
        <FormRow label="操作" group>
          <button
            type="button"
            disabled={forcing || selectedServerDisabled}
            onClick={onForceRefresh}
            className={btnPrimaryCls}
          >
            <RefreshCw className={`h-3.5 w-3.5 ${forcing ? 'animate-spin' : ''}`} />
            立即刷新
          </button>
        </FormRow>
        <LiveStatus
          role="log"
          atomic={false}
          className={
            forceLogs.length > 0
              ? 'mt-2 rounded-lg border border-border-default bg-surface-terminal p-2.5 font-mono text-xs space-y-1'
              : 'sr-only'
          }
        >
          {forceLogs.map((l, i) => {
            const isFailure = l.includes('刷新失败') || l.includes('拉取失败');
            return (
              <div
                key={i}
                className={
                  isFailure
                    ? 'text-red-700 dark:text-red-400'
                    : 'text-emerald-700 dark:text-emerald-400'
                }
              >
                {l}
              </div>
            );
          })}
        </LiveStatus>
      </div>

      <LazyModalPresence data={pickerOpen ? true : null}>
        {(_data, open) => (
          <EmbyRefreshPathPickerModal
            open={open}
            onClose={() => setPickerOpen(false)}
            onSelectPath={(path) => onChangePath(path)}
          />
        )}
      </LazyModalPresence>
    </Panel>
  );
}
