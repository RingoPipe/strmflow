import { Suspense, useId, useState } from 'react';
import { Plus, Save, Send } from 'lucide-react';
import type { OutboundWebhookConfig } from '../../types';
import { integrationsApi } from '../../api/integrations';
import { useConfigArrayModal } from '../../hooks/useConfigArrayModal';
import { useConfigDraft } from '../../hooks/useConfigDraft';
import { useUnsavedChangesGuard } from '../../hooks/useUnsavedChangesGuard';
import { useSubPageTitle } from '../../stores/pageTitleStore';
import { runMutation } from '../../utils/runMutation';
import { UnsavedChangesBar } from '../shared/UnsavedChangesBar';
import { createRetryableLazy } from '../shell/retryableLazy';
import {
  DeliveryDotMatrix,
  LazyModalPresence,
  MetricStrip,
  MetricStripCell,
  PageHeader,
  Skeleton,
  TabPanel,
  UnderlineTabs,
  btnPrimaryCls,
  btnSecondaryCls,
  useConfirm,
} from '../UiPrimitives';
import { CustomNotifyTab } from './CustomNotifyTab';
import { OutboundWebhookModal } from './OutboundWebhookModal';
import { OutboundWebhooksTab } from './OutboundWebhooksTab';
import { WeChatChannelTab } from './WeChatChannelTab';
import { createDefaultOutboundWebhook, removeWebhookAt, toggleWebhookEnabledAt } from './helpers';
import type { NotifyChannel, NotifyPipelinesPanelProps, NotifyTab } from './types';

const telegramChannelTabLoader = createRetryableLazy(() =>
  import('./TelegramChannelTab').then((m) => ({ default: m.TelegramChannelTab }))
);

export function NotifyPipelinesPanel({ config, onSaveConfig, notify }: NotifyPipelinesPanelProps) {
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

  const saveAll = async () => {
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
          value={<DeliveryDotMatrix states={channelHealthStates} />}
          sub={`共 ${activeChannels + enabledWebhooks} 个活跃目标`}
        />
      </MetricStrip>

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
            count: config.outbound_webhooks.length,
          },
        ]}
        active={tab}
        onChange={setTab}
      />

      <TabPanel id={`${tabsPrefix}-panel-${tab}`} labelledBy={`${tabsPrefix}-tab-${tab}`}>
        {tab === 'telegram' &&
          (() => {
            const TelegramChannelTab = telegramChannelTabLoader.getComponent();
            return (
              <Suspense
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
              >
                <TelegramChannelTab
                  value={channelDraft.telegram}
                  onChange={(telegram) => setChannelDraft((prev) => ({ ...prev, telegram }))}
                  notify={notify}
                />
              </Suspense>
            );
          })()}

        {tab === 'wechat' && (
          <WeChatChannelTab
            value={channelDraft.wechat}
            onChange={(wechat) => setChannelDraft((prev) => ({ ...prev, wechat }))}
          />
        )}

        {tab === 'custom' && (
          <CustomNotifyTab
            value={channelDraft.custom_notify}
            onChange={(custom_notify) => setChannelDraft((prev) => ({ ...prev, custom_notify }))}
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
        onDiscard={reset}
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
            notify={notify}
          />
        )}
      </LazyModalPresence>
    </div>
  );
}
