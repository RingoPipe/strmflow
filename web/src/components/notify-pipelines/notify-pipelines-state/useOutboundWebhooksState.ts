import type { AppConfig, OutboundWebhookConfig } from '../../../types/config';
import { useConfigArrayModal } from '../../../hooks/useConfigArrayModal';
import { notify } from '../../../stores/toastStore';
import { runMutation } from '../../../utils/runMutation';
import { useConfirm } from '../../ui/confirmContext';
import { createDefaultOutboundWebhook, removeWebhookAt, toggleWebhookEnabledAt } from '../helpers';
import { buildDeleteWebhookConfirmOptions, validateOutboundWebhookFields } from './channelHelpers';

interface UseOutboundWebhooksStateOptions {
  config: AppConfig;
  onSaveConfig: (next: AppConfig) => Promise<void>;
}

export function useOutboundWebhooksState({
  config,
  onSaveConfig,
}: UseOutboundWebhooksStateOptions) {
  const confirmDialog = useConfirm();

  const {
    editing: editWh,
    setEditing: setEditWh,
    isDirty: editWhDirty,
    saving: savingWh,
    fieldErrors: whFieldErrors,
    save: saveWebhookModal,
  } = useConfigArrayModal<OutboundWebhookConfig>({
    items: config.outbound_webhooks,
    onSaveList: (list) => onSaveConfig({ ...config, outbound_webhooks: list }),
    validateFields: validateOutboundWebhookFields,
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: '下游 Webhook 已保存',
  });

  const openAddWebhook = () => {
    setEditWh({
      idx: -1,
      item: createDefaultOutboundWebhook(),
    });
  };

  const openEditWebhook = (idx: number, item: OutboundWebhookConfig) => {
    setEditWh({ idx, item });
  };

  const closeWebhookModal = () => {
    setEditWh(null);
  };

  const toggleWebhookEnabled = async (idx: number, enabled: boolean) => {
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          outbound_webhooks: toggleWebhookEnabledAt(config.outbound_webhooks, idx, enabled),
        }),
      notify
    );
  };

  const deleteWebhook = async (idx: number) => {
    const target = config.outbound_webhooks[idx];
    if (!(await confirmDialog(buildDeleteWebhookConfirmOptions(target)))) {
      return;
    }
    await runMutation(
      () =>
        onSaveConfig({
          ...config,
          outbound_webhooks: removeWebhookAt(config.outbound_webhooks, idx),
        }),
      notify
    );
  };

  return {
    editWh,
    setEditWh,
    editWhDirty,
    savingWh,
    whFieldErrors,
    saveWebhookModal,
    openAddWebhook,
    openEditWebhook,
    closeWebhookModal,
    toggleWebhookEnabled,
    deleteWebhook,
  };
}
