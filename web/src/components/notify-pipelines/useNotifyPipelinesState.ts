import { useState } from 'react';
import type { AppConfig } from '../../types/config';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { saveAppConfig } from '../../stores/appDomainsStore';
import { useSubPageTitle } from '../../stores/pageTitleStore';
import { NOTIFY_TAB_LABELS, computeNotifyPanelMetrics } from './notifyPanelHelpers';
import { useNotifyChannelState } from './notify-pipelines-state/useNotifyChannelState';
import { useOutboundWebhooksState } from './notify-pipelines-state/useOutboundWebhooksState';
import type { NotifyTab } from './types';

export function useNotifyPipelinesState(config: AppConfig) {
  const onSaveConfig = async (next: AppConfig) => {
    await saveAppConfig(next);
  };
  const [tab, setTab] = useState<NotifyTab>('telegram');

  const channelState = useNotifyChannelState({
    config,
    tab,
    setTab,
    onSaveConfig,
  });

  useSubPageTitle(NOTIFY_TAB_LABELS[tab]);
  useUnsavedChangesGuard(channelState.isDirty, { label: '消息与 Webhook' });

  const webhookState = useOutboundWebhooksState({
    config,
    onSaveConfig,
  });

  const metrics = computeNotifyPanelMetrics(channelState.channelDraft, config.outbound_webhooks);

  return {
    tab,
    setTab,
    ...channelState,
    ...webhookState,
    metrics,
  };
}
