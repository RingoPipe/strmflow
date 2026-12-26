import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import type { OutboundWebhookConfig } from '../../types/config';
import { NotifyChannelTabsContent } from './NotifyChannelTabsContent';
import type { NotifyChannelDraft, NotifyChannelErrorField } from './notifyPanelHelpers';
import type { FieldErrors } from '../../hooks/useFieldErrors';

function makeDraft(): NotifyChannelDraft {
  const cfg = makeConfig();
  return {
    telegram: cfg.telegram,
    wechat: cfg.wechat,
    custom_notify: cfg.custom_notify,
  };
}

function makeWebhook(overrides: Partial<OutboundWebhookConfig> = {}): OutboundWebhookConfig {
  return {
    id: 'wh-1',
    name: 'Emby Bridge',
    enabled: true,
    url: 'http://127.0.0.1:9000/hook',
    timeout_seconds: 30,
    secret: '',
    format: 'native_json',
    notify_unmatched: true,
    expand_folder_delete: false,
    headers: {},
    custom_body_template: '',
    path_mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

describe('NotifyChannelTabsContent', () => {
  it('renders the WeChat tab panel with ARIA linkage and field errors', () => {
    const channelErrors: FieldErrors<NotifyChannelErrorField> = {
      'wechat.corpid': '请填写企业 ID',
      'wechat.agentid': '请填写应用 AgentId',
    };

    render(
      <NotifyChannelTabsContent
        tab="wechat"
        tabsPrefix="notify-tabs"
        channelDraft={makeDraft()}
        channelErrors={channelErrors}
        outboundWebhooks={[]}
        onChangeTelegram={vi.fn()}
        onChangeWeChat={vi.fn()}
        onChangeCustomNotify={vi.fn()}
        onToggleWebhookEnabled={vi.fn(async () => {})}
        onEditWebhook={vi.fn()}
        onDeleteWebhook={vi.fn(async () => {})}
      />
    );

    const panel = screen.getByRole('tabpanel');
    expect(panel).toHaveAttribute('id', 'notify-tabs-panel-wechat');
    expect(panel).toHaveAttribute('aria-labelledby', 'notify-tabs-tab-wechat');
    expect(screen.getByText('请填写企业 ID')).toBeInTheDocument();
    expect(screen.getByText('请填写应用 AgentId')).toBeInTheDocument();
  });

  it('renders the Custom Notify tab and forwards URL field errors and changes', async () => {
    const user = userEvent.setup();
    const onChangeCustomNotify = vi.fn();

    render(
      <NotifyChannelTabsContent
        tab="custom"
        tabsPrefix="notify-tabs"
        channelDraft={makeDraft()}
        channelErrors={{ 'custom.url': '请填写推送地址' }}
        outboundWebhooks={[]}
        onChangeTelegram={vi.fn()}
        onChangeWeChat={vi.fn()}
        onChangeCustomNotify={onChangeCustomNotify}
        onToggleWebhookEnabled={vi.fn(async () => {})}
        onEditWebhook={vi.fn()}
        onDeleteWebhook={vi.fn(async () => {})}
      />
    );

    expect(screen.getByText('请填写推送地址')).toBeInTheDocument();
    await user.click(screen.getByRole('switch', { name: '启用' }));
    expect(onChangeCustomNotify).toHaveBeenCalledWith(expect.objectContaining({ enabled: true }));
  });

  it('renders the Outbound Webhooks tab and wires edit/toggle/delete callbacks', async () => {
    const user = userEvent.setup();
    const onToggleWebhookEnabled = vi.fn(async () => {});
    const onEditWebhook = vi.fn();
    const onDeleteWebhook = vi.fn(async () => {});

    render(
      <NotifyChannelTabsContent
        tab="webhook"
        tabsPrefix="notify-tabs"
        channelDraft={makeDraft()}
        channelErrors={{}}
        outboundWebhooks={[makeWebhook()]}
        onChangeTelegram={vi.fn()}
        onChangeWeChat={vi.fn()}
        onChangeCustomNotify={vi.fn()}
        onToggleWebhookEnabled={onToggleWebhookEnabled}
        onEditWebhook={onEditWebhook}
        onDeleteWebhook={onDeleteWebhook}
      />
    );

    const panel = screen.getByRole('tabpanel');
    expect(panel).toHaveAttribute('id', 'notify-tabs-panel-webhook');
    await user.click(screen.getByRole('switch', { name: '启用 Webhook Emby Bridge' }));
    expect(onToggleWebhookEnabled).toHaveBeenCalledWith(0, false);

    await user.click(screen.getByRole('button', { name: '编辑 / 测试' }));
    expect(onEditWebhook).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '删除 Webhook Emby Bridge' }));
    expect(onDeleteWebhook).toHaveBeenCalledWith(0);
  });

  it('lazy-loads the Telegram tab and displays its chat_id error', async () => {
    render(
      <NotifyChannelTabsContent
        tab="telegram"
        tabsPrefix="notify-tabs"
        channelDraft={makeDraft()}
        channelErrors={{ 'telegram.chat_id': '请填写 Chat ID' }}
        outboundWebhooks={[]}
        onChangeTelegram={vi.fn()}
        onChangeWeChat={vi.fn()}
        onChangeCustomNotify={vi.fn()}
        onToggleWebhookEnabled={vi.fn(async () => {})}
        onEditWebhook={vi.fn()}
        onDeleteWebhook={vi.fn(async () => {})}
      />
    );

    expect(await screen.findByText('请填写 Chat ID', {}, { timeout: 5000 })).toBeInTheDocument();
  });
});
