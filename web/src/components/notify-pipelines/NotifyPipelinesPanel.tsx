import { useId } from 'react';
import { Plus, Save, Send } from 'lucide-react';
import type { AppConfig } from '../../types/config';
import { useAppConfig } from '../../stores/appDomainsStore';
import { UnsavedChangesBar } from '../shared/UnsavedChangesBar';
import { LazyModalPresence } from '../ui/LazyModalPresence';
import { PageHeader } from '../ui/PageHeader';
import { UnderlineTabs } from '../ui/UnderlineTabs';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { NotifyChannelTabsContent } from './NotifyChannelTabsContent';
import { NotifyMetricsStrip } from './NotifyMetricsStrip';
import { OutboundWebhookModal } from './OutboundWebhookModal';
import { useNotifyPipelinesState } from './useNotifyPipelinesState';

export function NotifyPipelinesPanel() {
  const config = useAppConfig();
  if (!config) return null;
  return <NotifyPipelinesPanelContent config={config} />;
}

function NotifyPipelinesPanelContent({ config }: { config: AppConfig }) {
  const tabsPrefix = useId();
  const state = useNotifyPipelinesState(config);
  const outboundWebhooks = Array.isArray(config.outbound_webhooks) ? config.outbound_webhooks : [];

  const activeTab = state.tab;

  return (
    <div className="max-w-[1440px] mx-auto w-full space-y-4">
      <PageHeader
        title="消息与 Webhook"
        description="通知通道、消息模板工作台与下游业务 Webhook 投递管理"
        actions={
          activeTab === 'webhook' ? (
            <button type="button" onClick={state.openAddWebhook} className={btnPrimaryCls}>
              <Plus className="h-3.5 w-3.5" aria-hidden="true" /> 添加 Webhook
            </button>
          ) : (
            <div className="flex gap-2">
              <button
                type="button"
                disabled={state.testing !== ''}
                aria-busy={state.testing !== ''}
                onClick={() => void state.testChannel(activeTab)}
                className={btnSecondaryCls}
              >
                <Send className="h-3.5 w-3.5" aria-hidden="true" />{' '}
                {state.testing !== '' ? '发送中...' : '测试发送'}
              </button>
              <button
                type="button"
                disabled={state.saving || !state.isDirty}
                aria-busy={state.saving}
                onClick={() => void state.saveAll()}
                className={btnPrimaryCls}
              >
                <Save className="h-3.5 w-3.5" aria-hidden="true" />{' '}
                {state.saving ? '保存中...' : '保存配置'}
              </button>
            </div>
          )
        }
      />

      <NotifyMetricsStrip
        activeChannels={state.metrics.activeChannels}
        enabledWebhooks={state.metrics.enabledWebhooks}
        totalWebhooks={outboundWebhooks.length}
        channelHealthStates={state.metrics.channelHealthStates}
      />

      <UnderlineTabs
        ariaLabel="消息与 Webhook 通道视图"
        idPrefix={tabsPrefix}
        tabs={[
          {
            key: 'telegram',
            label: 'Telegram',
            hasError: Boolean(
              state.channelErrors['telegram.chat_id'] ||
              state.channelErrors['telegram.api_base_url']
            ),
          },
          {
            key: 'wechat',
            label: '企业微信',
            hasError: Boolean(
              state.channelErrors['wechat.corpid'] ||
              state.channelErrors['wechat.agentid'] ||
              state.channelErrors['wechat.proxy_url'] ||
              state.channelErrors['wechat.default_pic_url'] ||
              state.channelErrors['wechat.default_link_url']
            ),
          },
          {
            key: 'custom',
            label: '自定义推送',
            hasError: Boolean(
              state.channelErrors['custom.url'] ||
              state.channelErrors['custom.headers'] ||
              state.channelErrors['custom.body_template']
            ),
          },
          {
            key: 'webhook',
            label: '下游业务 Webhook',
            count: outboundWebhooks.length,
          },
        ]}
        active={state.tab}
        onChange={state.setTab}
      />

      <NotifyChannelTabsContent
        tab={state.tab}
        tabsPrefix={tabsPrefix}
        channelDraft={state.channelDraft}
        channelErrors={state.channelErrors}
        outboundWebhooks={outboundWebhooks}
        webhookBusy={state.mutatingWh}
        onChangeTelegram={state.updateTelegram}
        onChangeWeChat={state.updateWeChat}
        onChangeCustomNotify={state.updateCustomNotify}
        onToggleWebhookEnabled={state.toggleWebhookEnabled}
        onEditWebhook={state.openEditWebhook}
        onDeleteWebhook={state.deleteWebhook}
      />

      <UnsavedChangesBar
        dirty={state.isDirty}
        saving={state.saving}
        onDiscard={state.discardChannelChanges}
        onSave={state.saveAll}
        saveLabel="保存配置"
      />

      <LazyModalPresence data={state.editWh}>
        {(editing, open) => (
          <OutboundWebhookModal
            open={open}
            editing={editing}
            dirty={state.editWhDirty}
            saving={state.savingWh}
            fieldErrors={state.whFieldErrors}
            onChange={state.setEditWh}
            onSave={state.saveWebhookModal}
            onClose={state.closeWebhookModal}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
