import { useEffect, useRef } from 'react';
import type {
  CloudMetaSyncPolicy,
  EmbyForceRefreshInspectResp,
  EmbyManualRefreshMode,
} from '../../api/integrations';
import { AlertBanner } from '../ui/AlertBanner';
import { FieldSelect, FormRow, Switch } from '../ui/FormControls';
import { SegmentedControl } from '../ui/SegmentedControl';
import { selectCls } from '../ui/styles';
import {
  buildCloudMetaSyncOptions,
  hasCloudMetaOverwriteConflict,
  isCloudMetaPullUnavailable,
  REFRESH_MODE_DESCRIPTIONS,
  REFRESH_MODE_OPTIONS,
  resolveCloudMetaSyncDescription,
} from './embyForceRefreshHelpers';

interface EmbyForceRefreshOptionsSectionProps {
  refreshMode: EmbyManualRefreshMode;
  cloudMetaSync: CloudMetaSyncPolicy;
  inspectResult: EmbyForceRefreshInspectResp | null;
  replaceAllMeta: boolean;
  replaceAllImages: boolean;
  syncExternalSubtitles: boolean;
  extractMissingMediaInfo: boolean;
  onChangeRefreshMode: (value: EmbyManualRefreshMode) => void;
  onChangeCloudMetaSync: (value: CloudMetaSyncPolicy) => void;
  onChangeReplaceAllMeta: (value: boolean) => void;
  onChangeReplaceAllImages: (value: boolean) => void;
  onChangeSyncExternalSubtitles: (value: boolean) => void;
  onChangeExtractMissingMediaInfo: (value: boolean) => void;
}

export function EmbyForceRefreshOptionsSection({
  refreshMode,
  cloudMetaSync,
  inspectResult,
  replaceAllMeta,
  replaceAllImages,
  syncExternalSubtitles,
  extractMissingMediaInfo,
  onChangeRefreshMode,
  onChangeCloudMetaSync,
  onChangeReplaceAllMeta,
  onChangeReplaceAllImages,
  onChangeSyncExternalSubtitles,
  onChangeExtractMissingMediaInfo,
}: EmbyForceRefreshOptionsSectionProps) {
  const cloudMetaOptions = buildCloudMetaSyncOptions(inspectResult);
  const hasPullOverwriteConflict = hasCloudMetaOverwriteConflict(
    cloudMetaSync,
    refreshMode,
    replaceAllMeta,
    replaceAllImages
  );
  const pullUnavailable = isCloudMetaPullUnavailable(inspectResult);
  const cloudMetaWrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    const el = cloudMetaWrapRef.current;
    if (!el) return;
    if (pullUnavailable) {
      el.setAttribute('inert', '');
    } else {
      el.removeAttribute('inert');
    }
  }, [pullUnavailable]);

  return (
    <>
      <FormRow
        label="网盘元数据预拉取"
        group
        extra={resolveCloudMetaSyncDescription(inspectResult, cloudMetaSync)}
      >
        <div className="space-y-2 pt-0.5">
          <div
            ref={cloudMetaWrapRef}
            aria-disabled={pullUnavailable || undefined}
            className={pullUnavailable ? 'opacity-60 pointer-events-none' : undefined}
          >
            <SegmentedControl
              ariaLabel="网盘元数据预拉取策略"
              value={pullUnavailable ? 'none' : cloudMetaSync}
              onChange={(next) => {
                if (!pullUnavailable) {
                  onChangeCloudMetaSync(next);
                }
              }}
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
    </>
  );
}
