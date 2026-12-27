import { Copy, RefreshCw } from 'lucide-react';
import { FieldInput, FieldTextarea, FormField } from '../../ui/FormControls';
import { IconButton } from '../../ui/IconButton';
import { btnSecondaryCls, inputCls, textareaCls } from '../../ui/styles';

const INSPECTOR_LABEL_CLS = 'block text-[11px] font-medium text-ink-muted mb-1';

interface WorkflowOverviewSectionProps {
  description: string;
  webhookUrl: string;
  visibleWebhookToken: string;
  rotatingToken: boolean;
  onDescriptionChange: (description: string) => void;
  onCopyWebhook: (message: string) => void;
  onRotateWebhookToken: () => void;
}

export function WorkflowOverviewSection({
  description,
  webhookUrl,
  visibleWebhookToken,
  rotatingToken,
  onDescriptionChange,
  onCopyWebhook,
  onRotateWebhookToken,
}: WorkflowOverviewSectionProps) {
  return (
    <div className="space-y-3">
      <div className="text-ink-muted">
        点击画布上的任意节点即可编辑参数；也可在下方配置工作流说明与 Webhook 触发密钥。
      </div>
      <FormField label="工作流描述" labelClassName={INSPECTOR_LABEL_CLS}>
        <FieldTextarea
          rows={2}
          value={description}
          onChange={(e) => onDescriptionChange(e.target.value)}
          placeholder="记录此工作流的用途..."
          className={`${textareaCls} py-1.5 text-xs`}
        />
      </FormField>
      <FormField
        label="外部 Webhook 触发地址 (POST)"
        labelClassName={INSPECTOR_LABEL_CLS}
        extra={
          visibleWebhookToken
            ? '此密钥仅在创建或重置后展示一次，请及时复制保存。'
            : '已有密钥不回显，保存时自动保留；如需新地址请点击右侧重置。'
        }
        extraClassName="mt-1 text-[10px] text-ink-muted"
      >
        <div className="flex items-center gap-1.5">
          <FieldInput
            readOnly
            value={webhookUrl}
            className={`${inputCls} font-mono text-[11px] bg-surface-subtle`}
          />
          {visibleWebhookToken && (
            <IconButton
              label="复制 URL"
              onClick={() => onCopyWebhook('已复制 Webhook 触发 URL')}
              className={`${btnSecondaryCls} px-2.5`}
            >
              <Copy className="h-3.5 w-3.5" aria-hidden="true" />
            </IconButton>
          )}
          <IconButton
            label="重置 Webhook 密钥"
            disabled={rotatingToken}
            onClick={onRotateWebhookToken}
            className={`${btnSecondaryCls} px-2.5`}
          >
            <RefreshCw
              className={`h-3.5 w-3.5 ${rotatingToken ? 'animate-spin' : ''}`}
              aria-hidden="true"
            />
          </IconButton>
        </div>
      </FormField>
    </div>
  );
}
