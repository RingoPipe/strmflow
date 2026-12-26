import { useEffect, useRef, useState } from 'react';
import type { AppConfig, OutboundWebhookConfig } from '../../../types/config';
import {
  type ConfigArrayModalState,
  useConfigArrayModal,
} from '../../../hooks/useConfigArrayModal';
import { notify } from '../../../stores/toastStore';
import { runMutation } from '../../../utils/runMutation';
import { useConfirm } from '../../ui/confirmContext';
import { createDefaultOutboundWebhook, removeWebhookAt, toggleWebhookEnabledAt } from '../helpers';
import { sanitizeOutboundWebhookForSubmit } from '../validationHelpers';
import {
  buildDeleteWebhookConfirmOptions,
  scheduleFocusFirstInvalidControl,
  validateOutboundWebhookFields,
} from './channelHelpers';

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
  const confirmingDeleteRef = useRef(false);
  const configRef = useRef(config);
  configRef.current = config;
  const cancelFocusRef = useRef<(() => void) | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      cancelFocusRef.current?.();
      cancelFocusRef.current = null;
    };
  }, []);

  const notifyIfMounted: typeof notify = (type, message, options) =>
    mountedRef.current ? notify(type, message, options) : 0;

  const safeWebhooks = Array.isArray(config.outbound_webhooks) ? config.outbound_webhooks : [];

  const {
    editing: editWh,
    setEditing: setEditWhRaw,
    isDirty: editWhDirty,
    saving: savingWh,
    fieldErrors: whFieldErrors,
    clearFieldError: clearWhFieldError,
    save: saveWebhookModalRaw,
  } = useConfigArrayModal<OutboundWebhookConfig>({
    items: safeWebhooks,
    onSaveList: (list) =>
      onSaveConfig({
        ...configRef.current,
        outbound_webhooks: list.map(sanitizeOutboundWebhookForSubmit),
      }),
    validateFields: validateOutboundWebhookFields,
    onSuccess: (msg) => notifyIfMounted('success', msg),
    onError: (msg) => notifyIfMounted('error', msg),
    successMessage: '下游 Webhook 已保存',
  });

  const setEditWh = (next: ConfigArrayModalState<OutboundWebhookConfig> | null) => {
    if (next && editWh) {
      if (next.item.name !== editWh.item.name) clearWhFieldError('name');
      if (next.item.url !== editWh.item.url) clearWhFieldError('url');
      if (next.item.headers !== editWh.item.headers) clearWhFieldError('headers');
      if (
        next.item.custom_body_template !== editWh.item.custom_body_template ||
        next.item.format !== 'custom_template'
      ) {
        clearWhFieldError('custom_body_template');
      }
    }
    setEditWhRaw(next);
  };

  const saveWebhookModal = async () => {
    const ok = await saveWebhookModalRaw();
    if (!ok && mountedRef.current) {
      cancelFocusRef.current?.();
      cancelFocusRef.current = scheduleFocusFirstInvalidControl();
    }
    return ok;
  };

  const openAddWebhook = () => {
    if (savingWh || mutatingRef.current) return;
    setEditWhRaw({
      idx: -1,
      item: createDefaultOutboundWebhook(),
    });
  };

  const openEditWebhook = (idx: number, item: OutboundWebhookConfig) => {
    if (savingWh || mutatingRef.current) return;
    setEditWhRaw({ idx, item });
  };

  const closeWebhookModal = () => {
    if (savingWh) return;
    setEditWhRaw(null);
  };

  const toggleWebhookEnabled = async (idx: number, enabled: boolean) => {
    if (mutatingRef.current || confirmingDeleteRef.current) return;
    const latestConfig = configRef.current;
    const latestList = Array.isArray(latestConfig.outbound_webhooks)
      ? latestConfig.outbound_webhooks
      : [];
    if (idx < 0 || idx >= latestList.length) return;
    mutatingRef.current = true;
    setMutatingWh(true);
    try {
      await runMutation(
        () =>
          onSaveConfig({
            ...configRef.current,
            outbound_webhooks: toggleWebhookEnabledAt(latestList, idx, enabled),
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
    if (mutatingRef.current || confirmingDeleteRef.current) return;
    const initialList = Array.isArray(configRef.current.outbound_webhooks)
      ? configRef.current.outbound_webhooks
      : [];
    const target = initialList[idx];
    if (!target) return;
    confirmingDeleteRef.current = true;
    let confirmed = false;
    try {
      confirmed = await confirmDialog(buildDeleteWebhookConfirmOptions(target));
    } finally {
      confirmingDeleteRef.current = false;
    }
    if (!confirmed || !mountedRef.current || mutatingRef.current) return;

    const latestConfig = configRef.current;
    const latestList = Array.isArray(latestConfig.outbound_webhooks)
      ? latestConfig.outbound_webhooks
      : [];
    const resolvedIdx = target.id ? latestList.findIndex((item) => item.id === target.id) : idx;
    if (resolvedIdx < 0 || resolvedIdx >= latestList.length) return;

    mutatingRef.current = true;
    setMutatingWh(true);
    try {
      await runMutation(
        () =>
          onSaveConfig({
            ...latestConfig,
            outbound_webhooks: removeWebhookAt(latestList, resolvedIdx),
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
