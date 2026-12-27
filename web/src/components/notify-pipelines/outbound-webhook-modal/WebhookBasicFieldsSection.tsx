import type { OutboundWebhookConfig, WebhookFormat } from '../../../types/config';
import { FieldInput, FieldSelect, FormRow, Switch } from '../../ui/FormControls';
import { SecretInput } from '../../ui/SecretInput';
import { btnDangerToolbarCls, btnSecondaryCls, inputCls, selectCls } from '../../ui/styles';
import { parseWebhookTimeoutSeconds } from '../helpers';
import { WEBHOOK_FORMAT_OPTIONS, getSecretFieldCopy, type UpdateOutboundWebhook } from './types';

interface WebhookBasicFieldsSectionProps {
  item: OutboundWebhookConfig;
  isEditing: boolean;
  fieldErrors: Record<string, string>;
  onUpdateItem: UpdateOutboundWebhook;
}

export function WebhookBasicFieldsSection({
  item,
  isEditing,
  fieldErrors,
  onUpdateItem,
}: WebhookBasicFieldsSectionProps) {
  const secretCopy = getSecretFieldCopy(isEditing, item.clear_secret);

  return (
    <>
      <FormRow label="名称" required error={fieldErrors.name}>
        <FieldInput
          value={item.name}
          onChange={(e) => onUpdateItem({ name: e.target.value })}
          className={inputCls}
        />
      </FormRow>
      <FormRow label="接收 URL" required error={fieldErrors.url}>
        <FieldInput
          value={item.url}
          onChange={(e) => onUpdateItem({ url: e.target.value })}
          className={`${inputCls} font-mono text-xs`}
        />
      </FormRow>
      <FormRow label="报文格式">
        <FieldSelect
          value={item.format}
          onChange={(e) => onUpdateItem({ format: e.target.value as WebhookFormat })}
          className={selectCls}
        >
          {WEBHOOK_FORMAT_OPTIONS.map((option) => (
            <option key={option.value} value={option.value}>
              {option.label}
            </option>
          ))}
        </FieldSelect>
      </FormRow>
      <FormRow label="签名密钥" tip={secretCopy.tip}>
        <div className="flex items-center gap-1.5">
          <div className="flex-1">
            <SecretInput
              value={item.secret}
              onChange={(v) => onUpdateItem({ secret: v, clear_secret: false })}
              placeholder={secretCopy.placeholder}
            />
          </div>
          {isEditing && (
            <button
              type="button"
              aria-pressed={Boolean(item.clear_secret)}
              onClick={() =>
                onUpdateItem({
                  secret: '',
                  clear_secret: !item.clear_secret,
                })
              }
              className={`${
                item.clear_secret ? btnDangerToolbarCls : btnSecondaryCls
              } whitespace-nowrap`}
            >
              {secretCopy.clearButtonLabel}
            </button>
          )}
        </div>
      </FormRow>
      <FormRow label="超时 (秒)">
        <FieldInput
          type="number"
          min={1}
          value={item.timeout_seconds}
          onChange={(e) =>
            onUpdateItem({ timeout_seconds: parseWebhookTimeoutSeconds(e.target.value) })
          }
          className={`${inputCls} font-mono text-xs tabular-nums w-32`}
        />
      </FormRow>
      <FormRow label="行为选项" group>
        <div className="flex flex-wrap gap-5 pt-1">
          <Switch
            checked={item.notify_unmatched}
            onChange={(v) => onUpdateItem({ notify_unmatched: v })}
            label="未匹配规则仍发送"
          />
          <Switch
            checked={item.expand_folder_delete}
            onChange={(v) => onUpdateItem({ expand_folder_delete: v })}
            label="目录删除展开为单文件"
          />
        </div>
      </FormRow>
    </>
  );
}
