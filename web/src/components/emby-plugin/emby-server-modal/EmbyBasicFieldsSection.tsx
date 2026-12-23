import type { EmbyServerConfig } from '../../../types/config';
import { FieldInput, FormRow } from '../../ui/FormControls';
import { SecretInput } from '../../ui/SecretInput';
import { inputCls } from '../../ui/styles';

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
  return (
    <>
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
      <FormRow label="公网地址" tip="用于入库消息卡片附带外部播放链接">
        <FieldInput
          value={item.public_host}
          onChange={(e) => onChangeItem({ ...item, public_host: e.target.value })}
          placeholder="https://emby.example.com"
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
          placeholder={isEditing ? '留空保持不变' : '请输入 Emby API Key'}
        />
      </FormRow>
      <FormRow label="通知延迟 (秒)" tip="文件写入后等待指定秒数再通知 Emby 扫库">
        <FieldInput
          type="number"
          min={0}
          value={item.time_delay}
          onChange={(e) => onChangeItem({ ...item, time_delay: Number(e.target.value) || 0 })}
          className={`${inputCls} font-mono text-xs w-32`}
        />
      </FormRow>
    </>
  );
}
