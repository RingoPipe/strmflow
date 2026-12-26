import type { OutboundWebhookConfig } from '../../types/config';
import type { FieldErrors } from '../../hooks/useFieldErrors';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyChunkBoundary } from '../ui/LazyChunkBoundary';
import { Skeleton } from '../ui/Status';
import { TabPanel } from '../ui/UnderlineTabs';
import { CustomNotifyTab } from './CustomNotifyTab';
import { OutboundWebhooksTab } from './OutboundWebhooksTab';
import { WeChatChannelTab } from './WeChatChannelTab';
import type { NotifyChannelDraft, NotifyChannelErrorField } from './notifyPanelHelpers';
import type { CustomNotifyConfig, NotifyTab, TelegramConfig, WeChatConfig } from './types';

const telegramChannelTabLoader = createRetryableLazy(() =>
  import('./TelegramChannelTab').then((m) => ({ default: m.TelegramChannelTab }))
);

interface NotifyChannelTabsContentProps {
  tab: NotifyTab;
  tabsPrefix: string;
  channelDraft: NotifyChannelDraft;
  channelErrors: FieldErrors<NotifyChannelErrorField>;
  outboundWebhooks: OutboundWebhookConfig[];
  webhookBusy?: boolean;
  onChangeTelegram: (telegram: TelegramConfig) => void;
  onChangeWeChat: (wechat: WeChatConfig) => void;
  onChangeCustomNotify: (custom_notify: CustomNotifyConfig) => void;
  onToggleWebhookEnabled: (idx: number, enabled: boolean) => Promise<void>;
  onEditWebhook: (idx: number, item: OutboundWebhookConfig) => void;
  onDeleteWebhook: (idx: number) => Promise<void>;
}

export function NotifyChannelTabsContent({
  tab,
  tabsPrefix,
  channelDraft,
  channelErrors,
  outboundWebhooks,
  webhookBusy = false,
  onChangeTelegram,
  onChangeWeChat,
  onChangeCustomNotify,
  onToggleWebhookEnabled,
  onEditWebhook,
  onDeleteWebhook,
}: NotifyChannelTabsContentProps) {
  return (
    <TabPanel id={`${tabsPrefix}-panel-${tab}`} labelledBy={`${tabsPrefix}-tab-${tab}`}>
      {tab === 'telegram' && (
        <LazyChunkBoundary
          loader={telegramChannelTabLoader}
          label="Telegram 通道配置"
          fallback={
            <div
              className="space-y-3 py-2"
              role="status"
              aria-busy="true"
              aria-label="正在加载 Telegram 通道配置"
            >
              <Skeleton className="h-24 w-full rounded-xl" />
              <Skeleton className="h-48 w-full rounded-xl" />
            </div>
          }
          resetKey={tab}
          render={(TelegramChannelTab) => (
            <TelegramChannelTab
              value={channelDraft.telegram}
              fieldErrors={{
                chat_id: channelErrors['telegram.chat_id'],
                api_base_url: channelErrors['telegram.api_base_url'],
              }}
              onChange={onChangeTelegram}
            />
          )}
        />
      )}

      {tab === 'wechat' && (
        <WeChatChannelTab
          value={channelDraft.wechat}
          fieldErrors={{
            corpid: channelErrors['wechat.corpid'],
            agentid: channelErrors['wechat.agentid'],
            proxy_url: channelErrors['wechat.proxy_url'],
            default_pic_url: channelErrors['wechat.default_pic_url'],
            default_link_url: channelErrors['wechat.default_link_url'],
          }}
          onChange={onChangeWeChat}
        />
      )}

      {tab === 'custom' && (
        <CustomNotifyTab
          value={channelDraft.custom_notify}
          fieldErrors={{
            url: channelErrors['custom.url'],
            headers: channelErrors['custom.headers'],
            body_template: channelErrors['custom.body_template'],
          }}
          onChange={onChangeCustomNotify}
        />
      )}

      {tab === 'webhook' && (
        <OutboundWebhooksTab
          webhooks={outboundWebhooks}
          busy={webhookBusy}
          onToggleEnabled={onToggleWebhookEnabled}
          onEdit={onEditWebhook}
          onDelete={onDeleteWebhook}
        />
      )}
    </TabPanel>
  );
}
