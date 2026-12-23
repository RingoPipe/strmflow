import type { OutboundWebhookConfig, WebhookFormat } from '../../../types/config';
import type { ConfigArrayModalState } from '../../../hooks/useConfigArrayModal';

export interface OutboundWebhookModalProps {
  open?: boolean;
  editing: ConfigArrayModalState<OutboundWebhookConfig>;
  dirty?: boolean;
  saving?: boolean;
  fieldErrors?: Record<string, string>;
  onChange: (next: ConfigArrayModalState<OutboundWebhookConfig>) => void;
  onSave: () => void;
  onClose: () => void;
}

export type UpdateOutboundWebhook = (patch: Partial<OutboundWebhookConfig>) => void;

export const WEBHOOK_FORMAT_OPTIONS: ReadonlyArray<{ value: WebhookFormat; label: string }> = [
  { value: 'native_json', label: '标准批量 JSON (HMAC 签名)' },
  { value: 'clouddrive2_compat', label: 'CloudDrive2 0.9.8 兼容格式' },
  { value: 'custom_template', label: '自定义 Body 模板' },
];

export const WEBHOOK_TEST_ACTION_OPTIONS: ReadonlyArray<{ value: string; label: string }> = [
  { value: 'create', label: 'create' },
  { value: 'delete', label: 'delete' },
];

export interface SecretFieldCopy {
  tip: string;
  placeholder: string;
  clearButtonLabel: string;
}

export function getSecretFieldCopy(isEditing: boolean, clearSecret?: boolean): SecretFieldCopy {
  const tip = isEditing
    ? '已保存的密钥不会回显，留空保存将保留原值；如需关闭 HMAC 签名请点击右侧清除按钮'
    : '可选，填写后发送请求将附带 HMAC 签名';

  const placeholder = clearSecret
    ? '保存后将清除密钥并关闭 HMAC 签名'
    : isEditing
      ? '留空保持不变'
      : '可选，用于 HMAC 签名';

  const clearButtonLabel = clearSecret ? '取消清除' : '清除密钥';

  return { tip, placeholder, clearButtonLabel };
}
