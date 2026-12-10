import { useId, useState } from 'react';
import { Plus, Save, Send } from 'lucide-react';
import type { OutboundWebhookConfig } from '../../types';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { getErrorMessage } from '../../utils/error';
import { UnsavedChangesBar } from '../shared/UnsavedChangesBar';
import { TabPanel, UnderlineTabs, btnPrimaryCls, btnSecondaryCls } from '../UiPrimitives';
import { CustomNotifyTab } from './CustomNotifyTab';
import { OutboundWebhookModal } from './OutboundWebhookModal';
import { OutboundWebhooksTab } from './OutboundWebhooksTab';
import { TelegramChannelTab } from './TelegramChannelTab';
import { WeChatChannelTab } from './WeChatChannelTab';
import { createDefaultOutboundWebhook, removeWebhookAt, toggleWebhookEnabledAt } from './helpers';
import type { NotifyChannel, NotifyPipelinesPanelProps, NotifyTab } from './types';

export function NotifyPipelinesPanel({ config, onSaveConfig, notify }: NotifyPipelinesPanelProps) {
  const [tab, setTab] = useState<NotifyTab>('telegram');
  const { draft, setDraft, isDirty, reset, runSave } = useConfigDraft(config);
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState('');
  const tabsPrefix = useId();

  useUnsavedChangesGuard(isDirty, { label: '消息与 Webhook' });

  const {
    editing: editWh,
    setEditing: setEditWh,
    save: saveWebhookModal,
  } = useConfigArrayModal<OutboundWebhookConfig>({
    items: draft.outbound_webhooks,
    onSaveList: (list) => runSave(() => onSaveConfig({ ...draft, outbound_webhooks: list })),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: '下游 Webhook 已保存',
  });

  const saveAll = async () => {
    setSaving(true);
    try {
      await runSave(() => onSaveConfig(draft));
      notify('success', '通知配置已保存');
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setSaving(false);
    }
  };

  const testChannel = async (ch: NotifyChannel) => {
    setTesting(ch);
    try {
      const res = await integrationsApi.testMessageNotify(ch, draft);
      notify('success', res.message);
    } catch (e: unknown) {
      notify('error', getErrorMessage(e));
    } finally {
      setTesting('');
    }
  };

  return (
    <div className="space-y-4">
      <UnderlineTabs
        ariaLabel="消息与 Webhook 通道视图"
        idPrefix={tabsPrefix}
        tabs={[
          { key: 'telegram', label: 'Telegram' },
          { key: 'wechat', label: '企业微信' },
          { key: 'custom', label: '自定义推送' },
          {
            key: 'webhook',
            label: '下游业务 Webhook',
            count: draft.outbound_webhooks.length,
          },
        ]}
        active={tab}
        onChange={setTab}
        right={
          tab === 'webhook' ? (
            <button
              type="button"
              onClick={() =>
                setEditWh({
                  idx: -1,
                  item: createDefaultOutboundWebhook(),
                })
              }
              className={btnPrimaryCls}
            >
              <Plus className="h-3.5 w-3.5" /> 添加 Webhook
            </button>
          ) : (
            <div className="flex gap-2">
              <button
                type="button"
                disabled={testing !== ''}
                onClick={() => testChannel(tab)}
                className={btnSecondaryCls}
              >
                <Send className="h-3.5 w-3.5" /> 测试发送
              </button>
              <button
                type="button"
                disabled={saving || !isDirty}
                onClick={saveAll}
                className={btnPrimaryCls}
              >
                <Save className="h-3.5 w-3.5" /> {saving ? '保存中...' : '保存配置'}
              </button>
            </div>
          )
        }
      />

      <TabPanel
        id={`${tabsPrefix}-panel-${tab}`}
        labelledBy={`${tabsPrefix}-tab-${tab}`}
        className="focus:outline-none"
      >
        {tab === 'telegram' && (
          <TelegramChannelTab
            value={draft.telegram}
            onChange={(telegram) => setDraft({ ...draft, telegram })}
          />
        )}

        {tab === 'wechat' && (
          <WeChatChannelTab
            value={draft.wechat}
            onChange={(wechat) => setDraft({ ...draft, wechat })}
          />
        )}

        {tab === 'custom' && (
          <CustomNotifyTab
            value={draft.custom_notify}
            onChange={(custom_notify) => setDraft({ ...draft, custom_notify })}
          />
        )}

        {tab === 'webhook' && (
          <OutboundWebhooksTab
            webhooks={draft.outbound_webhooks}
            onToggleEnabled={async (idx, enabled) => {
              const next = {
                ...draft,
                outbound_webhooks: toggleWebhookEnabledAt(draft.outbound_webhooks, idx, enabled),
              };
              await runSave(() => onSaveConfig(next));
            }}
            onEdit={(idx, item) => setEditWh({ idx, item })}
            onDelete={async (idx) => {
              const next = {
                ...draft,
                outbound_webhooks: removeWebhookAt(draft.outbound_webhooks, idx),
              };
              await runSave(() => onSaveConfig(next));
            }}
          />
        )}
      </TabPanel>

      <UnsavedChangesBar
        dirty={isDirty}
        saving={saving}
        onDiscard={reset}
        onSave={saveAll}
        saveLabel="保存配置"
      />

      {editWh && (
        <OutboundWebhookModal
          editing={editWh}
          onChange={setEditWh}
          onSave={saveWebhookModal}
          onClose={() => setEditWh(null)}
          notify={notify}
        />
      )}
    </div>
  );
}
