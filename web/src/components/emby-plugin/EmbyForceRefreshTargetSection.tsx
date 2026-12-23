import { FolderOpen } from 'lucide-react';
import type { EmbyForceRefreshInspectResp } from '../../api/integrations';
import type { EmbyServerConfig } from '../../types/config';
import { FieldInput, FieldSelect, FormRow } from '../ui/FormControls';
import { btnSecondaryCls, inputCls, selectCls } from '../ui/styles';
import { EmbyMetaInspectBanner } from './EmbyMetaInspectBanner';
import { formatEmbyServerOptionLabel } from './embyForceRefreshHelpers';

interface EmbyForceRefreshTargetSectionProps {
  servers: EmbyServerConfig[];
  forceServerId: string;
  selectedServerDisabled: boolean;
  forcePath: string;
  forcePathError?: string;
  inspectResult: EmbyForceRefreshInspectResp | null;
  inspectLoading: boolean;
  inspectError: string;
  onChangeServerId: (value: string) => void;
  onChangePath: (value: string) => void;
  onOpenPicker: () => void;
}

export function EmbyForceRefreshTargetSection({
  servers,
  forceServerId,
  selectedServerDisabled,
  forcePath,
  forcePathError,
  inspectResult,
  inspectLoading,
  inspectError,
  onChangeServerId,
  onChangePath,
  onOpenPicker,
}: EmbyForceRefreshTargetSectionProps) {
  return (
    <>
      <FormRow
        label="目标服务器"
        error={selectedServerDisabled ? '该服务器已禁用，请先启用或选择其他目标服务器' : undefined}
      >
        <FieldSelect
          value={forceServerId}
          onChange={(e) => onChangeServerId(e.target.value)}
          className={selectCls}
        >
          <option value="">全部已启用服务器</option>
          {servers.map((s) => (
            <option key={s.id} value={s.id} disabled={!s.enabled}>
              {formatEmbyServerOptionLabel(s)}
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
            <button type="button" onClick={onOpenPicker} className={`${btnSecondaryCls} shrink-0`}>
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
    </>
  );
}
