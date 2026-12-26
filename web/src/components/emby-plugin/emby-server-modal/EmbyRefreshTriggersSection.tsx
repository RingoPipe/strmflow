import type { EmbyServerConfig } from '../../../types/config';
import { FormRow, Switch } from '../../ui/FormControls';

interface EmbyRefreshTriggersSectionProps {
  item: EmbyServerConfig;
  onChangeItem: (next: EmbyServerConfig) => void;
}

export function EmbyRefreshTriggersSection({
  item,
  onChangeItem,
}: EmbyRefreshTriggersSectionProps) {
  const isJellyfin = item.server_type === 'jellyfin';

  return (
    <FormRow
      label="自动刷新触发"
      tip={
        isJellyfin
          ? 'Jellyfin 不支持 Emby 专属神医助手 SyncMediaInfo 接口，外挂字幕单集同步已自动禁用'
          : '开启「神医单集外挂字幕」后，新增或删除 .ass/.srt 等外挂字幕时将通过 StrmAssistant SyncMediaInfo 毫秒级刷新对应单集（0 次 ffprobe）'
      }
      group
    >
      <div className="space-y-2 pt-1">
        <div className="flex flex-wrap gap-5">
          <Switch
            checked={item.refresh_on_strm}
            onChange={(v) => onChangeItem({ ...item, refresh_on_strm: v })}
            label="STRM 增删"
          />
          <Switch
            checked={item.refresh_on_metadata}
            onChange={(v) => onChangeItem({ ...item, refresh_on_metadata: v })}
            label="元数据变更"
          />
          <Switch
            checked={item.refresh_on_wash}
            onChange={(v) => onChangeItem({ ...item, refresh_on_wash: v })}
            label="同名洗版"
          />
          <Switch
            checked={!isJellyfin && Boolean(item.sync_subtitles_via_strm_assistant)}
            disabled={isJellyfin}
            onChange={(v) => onChangeItem({ ...item, sync_subtitles_via_strm_assistant: v })}
            label="神医单集外挂字幕"
          />
        </div>
        {isJellyfin && (
          <p className="text-[11.5px] text-ink-muted">
            StrmAssistant（神医助手）外挂字幕同步仅适用于 Emby，Jellyfin 节点会自动跳过该接口。
          </p>
        )}
      </div>
    </FormRow>
  );
}
