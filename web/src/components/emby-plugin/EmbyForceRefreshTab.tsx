import { RefreshCw } from 'lucide-react';
import type { EmbyServerConfig } from '../../types/config';
import { FieldInput, FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { LiveStatus } from '../ui/Status';
import { Panel } from '../ui/Layout';
import { btnPrimaryCls, inputCls, selectCls } from '../ui/styles';

export interface EmbyForceRefreshForm {
  forceServerId: string;
  forcePath: string;
  forcePathError?: string;
  replaceAllMeta: boolean;
  replaceAllImages: boolean;
  syncExternalSubtitles: boolean;
  extractMissingMediaInfo: boolean;
}

export interface EmbyForceRefreshActions {
  onChangeServerId: (value: string) => void;
  onChangePath: (value: string) => void;
  onChangeReplaceAllMeta: (value: boolean) => void;
  onChangeReplaceAllImages: (value: boolean) => void;
  onChangeSyncExternalSubtitles: (value: boolean) => void;
  onChangeExtractMissingMediaInfo: (value: boolean) => void;
  onForceRefresh: () => Promise<void>;
}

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
  const {
    forceServerId,
    forcePath,
    forcePathError,
    replaceAllMeta,
    replaceAllImages,
    syncExternalSubtitles,
    extractMissingMediaInfo,
  } = form;
  const {
    onChangeServerId,
    onChangePath,
    onChangeReplaceAllMeta,
    onChangeReplaceAllImages,
    onChangeSyncExternalSubtitles,
    onChangeExtractMissingMediaInfo,
    onForceRefresh,
  } = actions;
  const selectedServer = forceServerId ? servers.find((s) => s.id === forceServerId) : undefined;
  const selectedServerDisabled = Boolean(selectedServer && !selectedServer.enabled);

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
          extra="支持直接粘贴本地 STRM、挂载路径（如 /mnt/media/...）、云端路径或直链；自动换算为对应 STRM 并套用路径映射，传目录时批量同步全部剧集。"
        >
          <FieldInput
            value={forcePath}
            onChange={(e) => onChangePath(e.target.value)}
            placeholder="/media/strm/动漫/葬送的芙莉莲"
            className={`${inputCls} font-mono text-xs`}
          />
        </FormRow>
        <FormRow label="刷新选项" group>
          <div className="flex flex-wrap gap-x-6 gap-y-2.5 pt-1">
            <Switch
              checked={replaceAllMeta}
              onChange={onChangeReplaceAllMeta}
              label="覆盖现有元数据 (ReplaceAllMetadata)"
            />
            <Switch
              checked={replaceAllImages}
              onChange={onChangeReplaceAllImages}
              label="重刷海报图片 (ReplaceAllImages)"
            />
          </div>
        </FormRow>
        <FormRow
          label="神医精准同步"
          tip="基于 StrmAssistant SyncMediaInfo 接口，仅针对目标单集或目录内剧集生效，绝不触发全库扫描、片头声纹或 .bif 缩略图"
          extra="单独勾选下方开关并关闭上方元数据/海报选项时，可仅刷新外挂字幕而不改动现有元数据与海报。"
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
            const isFailure = l.includes('刷新失败');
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
    </Panel>
  );
}
