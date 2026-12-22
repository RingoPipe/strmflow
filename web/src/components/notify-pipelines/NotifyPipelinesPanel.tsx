import { useId, useState } from 'react';
import { Plus, Save, Send } from 'lucide-react';
import type { AppConfig, OutboundWebhookConfig } from '../../types/config';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import {
  type FieldErrors,
  focusFirstInvalidControl,
  useFieldErrors,
} from '../../hooks/useFieldErrors';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { saveAppConfig, useAppConfig } from '../../stores/appDomainsStore';
import { useSubPageTitle } from '../../stores/pageTitleStore';
import { notify } from '../../stores/toastStore';
import { runMutation } from '../../utils/runMutation';
import { UnsavedChangesBar } from '../shared/UnsavedChangesBar';
import { createRetryableLazy } from '../shell/retryableLazy';
import { LazyChunkBoundary } from '../ui/LazyChunkBoundary';
import { DeliveryDotMatrix } from '../ui/DeliveryDotMatrix';
import { LazyModalPresence } from '../ui/LazyModalPresence';
import { MetricStrip, MetricStripCell } from '../ui/PrecisionPrimitives';
import { PageHeader } from '../ui/PageHeader';
import { Skeleton } from '../ui/Status';
import { TabPanel, UnderlineTabs } from '../ui/UnderlineTabs';
import { btnPrimaryCls, btnSecondaryCls } from '../ui/styles';
import { useConfirm } from '../ui/confirmContext';
import { CustomNotifyTab } from './CustomNotifyTab';
import { OutboundWebhookModal } from './OutboundWebhookModal';
import { OutboundWebhooksTab } from './OutboundWebhooksTab';
import { WeChatChannelTab } from './WeChatChannelTab';
import { createDefaultOutboundWebhook, removeWebhookAt, toggleWebhookEnabledAt } from './helpers';
import type { NotifyChannel, NotifyTab } from './types';

const telegramChannelTabLoader = createRetryableLazy(() =>
  import('./TelegramChannelTab').then((m) => ({ default: m.TelegramChannelTab }))
);

export function NotifyPipelinesPanel() {
  const config = useAppConfig();
  if (!config) return null;
  return <NotifyPipelinesPanelContent config={config} />;
}

function NotifyPipelinesPanelContent({ config }: { config: AppConfig }) {
  const onSaveConfig = async (next: AppConfig) => {
    await saveAppConfig(next);
  };
  const [tab, setTab] = useState<NotifyTab>('telegram');
  const confirmDialog = useConfirm();
  const {
    draft: channelDraft,
    setDraft: setChannelDraft,
    isDirty,
    reset,
    runSave,
  } = useConfigDraft(config, {
    select: (cfg) => ({
      telegram: cfg.telegram,
      wechat: cfg.wechat,
      custom_notify: cfg.custom_notify,
    }),
  });
  const [saving, setSaving] = useState(false);
  const [testing, setTesting] = useState('');
  const channelErrors = useFieldErrors<
    'telegram.chat_id' | 'wechat.corpid' | 'wechat.agentid' | 'custom.url'
  >();
  const tabsPrefix = useId();
  const tabLabels: Record<NotifyTab, string> = {
    telegram: 'Telegram',
    wechat: '企业微信',
    custom: '自定义推送',
    webhook: '下游业务 Webhook',
  };
  useSubPageTitle(tabLabels[tab]);

  useUnsavedChangesGuard(isDirty, { label: '消息与 Webhook' });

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
    validateFields: (item) => ({
      name: !item.name.trim() ? '请填写名称' : undefined,
      url: !item.url.trim() ? '请填写接收 URL' : undefined,
    }),
    onSuccess: (msg) => notify('success', msg),
    onError: (msg) => notify('error', msg),
    successMessage: '下游 Webhook 已保存',
  });

  const collectChannelErrors = (
    channels: NotifyChannel[],
    requireWhenDisabled: boolean
  ): FieldErrors<'telegram.chat_id' | 'wechat.corpid' | 'wechat.agentid' | 'custom.url'> => {
    const next: FieldErrors<
      'telegram.chat_id' | 'wechat.corpid' | 'wechat.agentid' | 'custom.url'
    > = {};
    if (
      channels.includes('telegram') &&
      (requireWhenDisabled || channelDraft.telegram.enabled) &&
      !channelDraft.telegram.chat_id.trim()
    ) {
      next['telegram.chat_id'] = '请填写 Chat ID';
    }
    if (
      channels.includes('wechat') &&
      (requireWhenDisabled || channelDraft.wechat.enabled) &&
      channelDraft.wechat.mode !== 'webhook_bot'
    ) {
      if (!channelDraft.wechat.corpid.trim()) {
        next['wechat.corpid'] = '请填写 CorpID';
      }
      if (!channelDraft.wechat.agentid.trim()) {
        next['wechat.agentid'] = '请填写 AgentId';
      }
    }
    if (
      channels.includes('custom') &&
      (requireWhenDisabled || channelDraft.custom_notify.enabled) &&
      !channelDraft.custom_notify.url.trim()
    ) {
      next['custom.url'] = '请填写请求 URL';
    }
    return next;
  };

  const saveAll = async () => {
    const next = collectChannelErrors(['telegram', 'wechat', 'custom'], false);
    const firstKey = Object.keys(next)[0] as
      'telegram.chat_id' | 'wechat.corpid' | 'wechat.agentid' | 'custom.url' | undefined;
    if (firstKey) {
      channelErrors.setErrors(next);
      const targetTab: NotifyTab = firstKey.startsWith('telegram.')
        ? 'telegram'
        : firstKey.startsWith('wechat.')
          ? 'wechat'
          : 'custom';
      if (tab !== targetTab) setTab(targetTab);
      if (typeof window !== 'undefined' && typeof window.requestAnimationFrame === 'function') {
        window.requestAnimationFrame(() => focusFirstInvalidControl());
      } else {
        focusFirstInvalidControl();
      }
      return;
    }
    channelErrors.clearAll();
    setSaving(true);
    try {
      await runMutation(async () => {
        await runSave(() =>
          onSaveConfig({
            ...config,
            telegram: channelDraft.telegram,
            wechat: channelDraft.wechat,
            custom_notify: channelDraft.custom_notify,
          })
        );
        notify('success', '通知配置已保存');
      }, notify);
    } finally {
      setSaving(false);
    }
  };

  const testChannel = async (ch: NotifyChannel) => {
    if (!channelErrors.validate(() => collectChannelErrors([ch], true))) {
      return;
    }
    setTesting(ch);
    try {
      await runMutation(async () => {
        const res = await integrationsApi.testMessageNotify(ch, {
          ...config,
          telegram: channelDraft.telegram,
          wechat: channelDraft.wechat,
          custom_notify: channelDraft.custom_notify,
        });
        notify('success', res.message);
      }, notify);
    } finally {
      setTesting('');
    }
  };

  const activeChannels = [
    channelDraft.telegram.enabled,
    channelDraft.wechat.enabled,
    channelDraft.custom_notify.enabled,
  ].filter(Boolean).length;
  const enabledWebhooks = config.outbound_webhooks.filter((w) => w.enabled).length;
  const channelHealthStates: Array<'ok' | 'fail' | 'idle'> = [
    channelDraft.telegram.enabled ? 'ok' : 'idle',
    channelDraft.wechat.enabled ? 'ok' : 'idle',
    channelDraft.custom_notify.enabled ? 'ok' : 'idle',
    ...config.outbound_webhooks
      .slice(0, 7)
      .map((w) => (w.enabled ? ('ok' as const) : ('idle' as const))),
  ];

  return (
    <div className="space-y-4">
      <PageHeader
        title="消息与 Webhook"
        description="通知通道、消息模板工作台与下游业务 Webhook 投递管理"
        actions={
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

      <MetricStrip columns={3}>
        <MetricStripCell
          label="已启用消息通道"
          value={
            <>
              {activeChannels}
              <span className="text-sm font-normal text-ink-muted"> / 3</span>
            </>
          }
          sub="Telegram · 企业微信 · 自定义"
        />
        <MetricStripCell
          label="下游业务 Webhook"
          value={
            <>
              {enabledWebhooks}
              <span className="text-sm font-normal text-ink-muted">
                {' '}
                / {config.outbound_webhooks.length}
              </span>
            </>
          }
          sub="启用 / 已配置"
        />
        <MetricStripCell
          label="通道与端点就绪矩阵"
          value={<DeliveryDotMatrix states={channelHealthStates} label="通道与端点就绪状态" />}
          sub={`共 ${activeChannels + enabledWebhooks} 个活跃目标`}
        />
      </MetricStrip>

      <UnderlineTabs
        ariaLabel="消息与 Webhook 通道视图"
        idPrefix={tabsPrefix}
        tabs={[
          {
            key: 'telegram',
            label: 'Telegram',
            hasError: Boolean(channelErrors.errors['telegram.chat_id']),
          },
          {
            key: 'wechat',
            label: '企业微信',
            hasError: Boolean(
              channelErrors.errors['wechat.corpid'] || channelErrors.errors['wechat.agentid']
            ),
          },
          {
            key: 'custom',
            label: '自定义推送',
            hasError: Boolean(channelErrors.errors['custom.url']),
          },
          {
            key: 'webhook',
            label: '下游业务 Webhook',
            count: config.outbound_webhooks.length,
          },
        ]}
        active={tab}
        onChange={setTab}
      />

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
                fieldErrors={{ chat_id: channelErrors.errors['telegram.chat_id'] }}
                onChange={(telegram) => {
                  if (telegram.chat_id !== channelDraft.telegram.chat_id || !telegram.enabled) {
                    channelErrors.clearField('telegram.chat_id');
                  }
                  setChannelDraft((prev) => ({ ...prev, telegram }));
                }}
              />
            )}
          />
        )}

        {tab === 'wechat' && (
          <WeChatChannelTab
            value={channelDraft.wechat}
            fieldErrors={{
              corpid: channelErrors.errors['wechat.corpid'],
              agentid: channelErrors.errors['wechat.agentid'],
            }}
            onChange={(wechat) => {
              if (
                wechat.corpid !== channelDraft.wechat.corpid ||
                !wechat.enabled ||
                wechat.mode === 'webhook_bot'
              ) {
                channelErrors.clearField('wechat.corpid');
              }
              if (
                wechat.agentid !== channelDraft.wechat.agentid ||
                !wechat.enabled ||
                wechat.mode === 'webhook_bot'
              ) {
                channelErrors.clearField('wechat.agentid');
              }
              setChannelDraft((prev) => ({ ...prev, wechat }));
            }}
          />
        )}

        {tab === 'custom' && (
          <CustomNotifyTab
            value={channelDraft.custom_notify}
            fieldErrors={{ url: channelErrors.errors['custom.url'] }}
            onChange={(custom_notify) => {
              if (custom_notify.url !== channelDraft.custom_notify.url || !custom_notify.enabled) {
                channelErrors.clearField('custom.url');
              }
              setChannelDraft((prev) => ({ ...prev, custom_notify }));
            }}
          />
        )}

        {tab === 'webhook' && (
          <OutboundWebhooksTab
            webhooks={config.outbound_webhooks}
            onToggleEnabled={async (idx, enabled) => {
              await runMutation(
                () =>
                  onSaveConfig({
                    ...config,
                    outbound_webhooks: toggleWebhookEnabledAt(
                      config.outbound_webhooks,
                      idx,
                      enabled
                    ),
                  }),
                notify
              );
            }}
            onEdit={(idx, item) => setEditWh({ idx, item })}
            onDelete={async (idx) => {
              const target = config.outbound_webhooks[idx];
              const label = target?.name ? `「${target.name}」` : '';
              if (
                !(await confirmDialog({
                  title: '删除下游 Webhook',
                  message: `删除下游 Webhook${label}？`,
                  confirmLabel: '确认删除',
                }))
              ) {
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
            }}
          />
        )}
      </TabPanel>

      <UnsavedChangesBar
        dirty={isDirty}
        saving={saving}
        onDiscard={() => {
          channelErrors.clearAll();
          reset();
        }}
        onSave={saveAll}
        saveLabel="保存配置"
      />

      <LazyModalPresence data={editWh}>
        {(editing, open) => (
          <OutboundWebhookModal
            open={open}
            editing={editing}
            dirty={editWhDirty}
            saving={savingWh}
            fieldErrors={whFieldErrors}
            onChange={setEditWh}
            onSave={saveWebhookModal}
            onClose={() => setEditWh(null)}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
