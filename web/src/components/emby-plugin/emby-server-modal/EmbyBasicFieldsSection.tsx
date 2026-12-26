import type { EmbyServerConfig, MediaServerType } from '../../../types/config';
import { FieldInput, FieldSelect, FormRow } from '../../ui/FormControls';
import { SecretInput } from '../../ui/SecretInput';
import { inputCls } from '../../ui/styles';
import { sanitizeEmbyTimeDelay } from '../embyPluginHelpers';

interface EmbyBasicFieldsSectionProps {
  item: EmbyServerConfig;
  isEditing: boolean;
  fieldErrors: Record<string, string>;
  onChangeItem: (next: EmbyServerConfig) => void;
}

export function EmbyBasicFieldsSection({
  item,
  isEditing,
  fieldErrors,
  onChangeItem,
}: EmbyBasicFieldsSectionProps) {
  const serverType: MediaServerType = item.server_type === 'jellyfin' ? 'jellyfin' : 'emby';
  const serverLabel = serverType === 'jellyfin' ? 'Jellyfin' : 'Emby';

  const handleServerTypeChange = (nextType: MediaServerType) => {
    onChangeItem({
      ...item,
      server_type: nextType,
      sync_subtitles_via_strm_assistant:
        nextType === 'jellyfin' ? false : item.sync_subtitles_via_strm_assistant,
    });
  };

  return (
    <>
      <FormRow
        label="服务器类型"
        tip="Jellyfin 使用无 /emby 前缀的标准路由与 X-Emby-Token 鉴权（反向代理子路径如 /jellyfin 会自动保留）"
      >
        <FieldSelect
          value={serverType}
          onChange={(e) =>
            handleServerTypeChange(e.target.value === 'jellyfin' ? 'jellyfin' : 'emby')
          }
          className={`${inputCls} w-48`}
        >
          <option value="emby">Emby</option>
          <option value="jellyfin">Jellyfin</option>
        </FieldSelect>
      </FormRow>
      <FormRow label="名称" required error={fieldErrors.name}>
        <FieldInput
          value={item.name}
          onChange={(e) => onChangeItem({ ...item, name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="内网地址 (Host)" required error={fieldErrors.host}>
        <FieldInput
          value={item.host}
          onChange={(e) => onChangeItem({ ...item, host: e.target.value })}
          placeholder="http://192.168.1.10:8096"
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="公网地址"
        error={fieldErrors.public_host}
        tip="用于入库消息卡片附带外部播放链接"
      >
        <FieldInput
          value={item.public_host}
          onChange={(e) => onChangeItem({ ...item, public_host: e.target.value })}
          placeholder={
            serverType === 'jellyfin' ? 'https://jellyfin.example.com' : 'https://emby.example.com'
          }
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow
        label="API Key"
        required={!isEditing}
        error={fieldErrors.api_key}
        tip={isEditing ? '已保存的 API Key 不会回显，留空保存将保留原值' : undefined}
      >
        <SecretInput
          value={item.api_key}
          onChange={(v) => onChangeItem({ ...item, api_key: v })}
          placeholder={isEditing ? '留空保持不变' : `请输入 ${serverLabel} API Key`}
        />
      </FormRow>
      <FormRow label="通知延迟 (秒)" tip={`文件写入后等待指定秒数再通知 ${serverLabel} 扫库`}>
        <FieldInput
          type="number"
          min={0}
          max={3600}
          value={item.time_delay}
          onChange={(e) =>
            onChangeItem({ ...item, time_delay: sanitizeEmbyTimeDelay(e.target.value) })
          }
          className={`${inputCls} font-mono text-xs w-32`}
        />
      </FormRow>
    </>
  );
}
