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
  return (
    <FormRow
      label="自动刷新触发"
      tip="开启「神医单集外挂字幕」后，新增或删除 .ass/.srt 等外挂字幕时将通过 StrmAssistant SyncMediaInfo 毫秒级刷新对应单集（0 次 ffprobe）"
      group
    >
      <div className="flex flex-wrap gap-5 pt-1">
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
          checked={Boolean(item.sync_subtitles_via_strm_assistant)}
          onChange={(v) => onChangeItem({ ...item, sync_subtitles_via_strm_assistant: v })}
          label="神医单集外挂字幕"
        />
      </div>
    </FormRow>
  );
}
