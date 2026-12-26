import { useEffect, useRef, useState } from 'react';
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
  const [mutatingWh, setMutatingWh] = useState(false);
  const mountedRef = useRef(true);
  const mutatingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const notifyIfMounted: typeof notify = (type, message, options) =>
    mountedRef.current ? notify(type, message, options) : 0;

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
    onSuccess: (msg) => notifyIfMounted('success', msg),
    onError: (msg) => notifyIfMounted('error', msg),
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
    if (savingWh) return;
    setEditWh(null);
  };

  const toggleWebhookEnabled = async (idx: number, enabled: boolean) => {
    if (mutatingRef.current) return;
    mutatingRef.current = true;
    setMutatingWh(true);
    try {
      await runMutation(
        () =>
          onSaveConfig({
            ...config,
            outbound_webhooks: toggleWebhookEnabledAt(config.outbound_webhooks, idx, enabled),
          }),
        notifyIfMounted
      );
    } finally {
      mutatingRef.current = false;
      if (mountedRef.current) {
        setMutatingWh(false);
      }
    }
  };

  const deleteWebhook = async (idx: number) => {
    if (mutatingRef.current) return;
    const target = config.outbound_webhooks[idx];
    if (!(await confirmDialog(buildDeleteWebhookConfirmOptions(target)))) {
      return;
    }
    if (!mountedRef.current || mutatingRef.current) return;
    mutatingRef.current = true;
    setMutatingWh(true);
    try {
      await runMutation(
        () =>
          onSaveConfig({
            ...config,
            outbound_webhooks: removeWebhookAt(config.outbound_webhooks, idx),
          }),
        notifyIfMounted
      );
    } finally {
      mutatingRef.current = false;
      if (mountedRef.current) {
        setMutatingWh(false);
      }
    }
  };

  return {
    editWh,
    setEditWh,
    editWhDirty,
    savingWh,
    mutatingWh,
    whFieldErrors,
    saveWebhookModal,
    openAddWebhook,
    openEditWebhook,
    closeWebhookModal,
    toggleWebhookEnabled,
    deleteWebhook,
  };
}
