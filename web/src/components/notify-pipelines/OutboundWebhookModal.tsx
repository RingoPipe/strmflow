import type { OutboundWebhookConfig } from '../../types/config';
import { Modal } from '../ui/Modal';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import type { OutboundWebhookModalProps } from './outbound-webhook-modal/types';
import { WebhookBasicFieldsSection } from './outbound-webhook-modal/WebhookBasicFieldsSection';
import { WebhookPayloadAndRulesSection } from './outbound-webhook-modal/WebhookPayloadAndRulesSection';
import { WebhookSimulateTestSection } from './outbound-webhook-modal/WebhookSimulateTestSection';

export function OutboundWebhookModal({
  open = true,
  editing,
  dirty = false,
  saving = false,
  fieldErrors = {},
  onChange,
  onSave,
  onClose,
}: OutboundWebhookModalProps) {
  const isEditing = editing.idx >= 0;
  const updateItem = (patch: Partial<OutboundWebhookConfig>) =>
    onChange({ ...editing, item: { ...editing.item, ...patch } });

  return (
    <Modal
      open={open}
      title={isEditing ? '编辑下游 Webhook' : '添加下游 Webhook'}
      widthCls="max-w-2xl"
      dirty={dirty}
      busy={saving}
      onClose={onClose}
      footer={({ requestClose }) => (
        <>
          <button
            type="button"
            disabled={saving}
            onClick={requestClose}
            className={btnSecondaryCls}
          >
            取消
          </button>
          <button type="button" disabled={saving} onClick={onSave} className={btnPrimaryCls}>
            {saving ? '保存中...' : '保存'}
          </button>
        </>
      )}
    >
      <WebhookBasicFieldsSection
        item={editing.item}
        isEditing={isEditing}
        fieldErrors={fieldErrors}
        onUpdateItem={updateItem}
      />
      <WebhookPayloadAndRulesSection item={editing.item} onUpdateItem={updateItem} />
      <WebhookSimulateTestSection item={editing.item} />
    </Modal>
  );
}
