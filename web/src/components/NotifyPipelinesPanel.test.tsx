import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, beforeAll, describe, expect, it, vi } from 'vitest';
import { authApi } from '../api/auth';
import { setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { getToasts } from '../stores/toastStore';
import { NotifyPipelinesPanel } from './notify-pipelines';
import { ConfirmProvider } from './ui/ConfirmDialog';
import type { AppConfig, OutboundWebhookConfig } from '../types/config';
import { installFetchRouter, jsonResponse, makeConfig, makeOverview } from '../test/fixtures';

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
    custom_body_template: '{"path":"{{FILE_PATH}}"}',
    path_mappings: [],
    regex_mappings: [],
    ...overrides,
  };
}

function renderNotifyPanel(options?: {
  config?: AppConfig;
  onSaveConfig?: (next: AppConfig) => Promise<void>;
}) {
  const initialConfig = options?.config ?? makeConfig();
  const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(
    options?.onSaveConfig ?? (async () => {})
  );

  setAppDomainsStateForTest({ config: initialConfig });
  vi.spyOn(authApi, 'saveConfig').mockImplementation(async (next) => {
    await onSaveConfig(next);
    return structuredClone(next);
  });
  vi.spyOn(authApi, 'getOverview').mockResolvedValue(makeOverview());

  const view = render(
    <ConfirmProvider>
      <NotifyPipelinesPanel />
    </ConfirmProvider>
  );
  return { ...view, onSaveConfig };
}

describe('NotifyPipelinesPanel', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  beforeAll(async () => {
    await Promise.all([
      import('./notify-pipelines/TelegramChannelTab'),
      import('./notify-pipelines/TelegramTemplateStudioModal'),
    ]);
  }, 30_000);

  it('edits Telegram settings, sends test notification, and saves configuration', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/test/notify': () => ({ message: 'Telegram 测试消息已送达' }),
    });

    const { onSaveConfig } = renderNotifyPanel();

    const saveBtn = screen.getByRole('button', { name: /保存配置/ });
    expect(saveBtn).toBeDisabled();

    await user.type(
      await screen.findByRole('textbox', { name: /Chat ID/ }, { timeout: 5000 }),
      '-100123456'
    );
    await user.click(screen.getByRole('switch', { name: '增量变更' }));

    expect(saveBtn).toBeEnabled();

    // Send test notification
    await user.click(screen.getByRole('button', { name: /测试发送/ }));
    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].url).toBe('/api/test/notify');
    expect(calls[0].body.channel).toBe('telegram');
    expect(calls[0].body.config.telegram.chat_id).toBe('-100123456');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Telegram 测试消息已送达' })
    );

    // Save config
    await user.click(saveBtn);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '通知配置已保存' })
    );
    expect(saveBtn).toBeDisabled();
  });

  it('switches WeChat mode between app and webhook_bot and hides Custom Notify body on GET', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/test/notify': () => jsonResponse({ error: '无效的 Webhook Key' }, 400),
    });

    renderNotifyPanel();

    // Switch to WeChat tab
    await user.click(screen.getByRole('tab', { name: '企业微信' }));
    expect(screen.getByRole('textbox', { name: /CorpID/ })).toBeInTheDocument();
    expect(screen.queryByText('Webhook Key')).not.toBeInTheDocument();

    // Switch mode to webhook_bot
    await user.selectOptions(screen.getByLabelText('接入模式'), 'webhook_bot');
    expect(screen.queryByRole('textbox', { name: /CorpID/ })).not.toBeInTheDocument();
    expect(screen.getByText('Webhook Key')).toBeInTheDocument();

    // Test failure displays error toast
    await user.click(screen.getByRole('button', { name: /测试发送/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '无效的 Webhook Key' })
      );
    });

    // Switch to Custom Notify tab
    await user.click(screen.getByRole('tab', { name: '自定义推送' }));
    expect(screen.getByLabelText('Body 模板')).toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText('请求方法'), 'GET');
    expect(screen.queryByLabelText('Body 模板')).not.toBeInTheDocument();
  });

  it('manages outbound webhooks: empty state, create modal with template vars, simulate test, toggle, and delete', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/test/outbound-webhook': () => ({ results: ['200 OK (12ms)'] }),
    });

    const { onSaveConfig } = renderNotifyPanel({
      config: makeConfig({ outbound_webhooks: [] }),
    });

    // Switch to Outbound Webhooks tab
    await user.click(screen.getByRole('tab', { name: /下游业务 Webhook/ }));
    expect(screen.getByText('暂无下游 Webhook')).toBeInTheDocument();

    // Open Add Webhook modal
    await user.click(screen.getByRole('button', { name: /添加 Webhook/ }));
    const dialog = await screen.findByRole('dialog', { name: '添加下游 Webhook' });

    const nameInput = within(dialog).getByLabelText(/名称/);
    await user.clear(nameInput);
    await user.type(nameInput, 'Media Hook');

    // Switch format to custom_template and insert {{TASK_NAME}} variable
    await user.selectOptions(within(dialog).getByLabelText('报文格式'), 'custom_template');
    await user.click(within(dialog).getByRole('button', { name: '{{TASK_NAME}}' }));
    expect(within(dialog).getByLabelText<HTMLTextAreaElement>('Body 模板').value).toContain(
      '{{TASK_NAME}}'
    );

    // Run simulate push test inside modal
    await user.click(within(dialog).getByRole('button', { name: '发送' }));
    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0].url).toBe('/api/test/outbound-webhook');
    expect(calls[0].body.action).toBe('create');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '200 OK (12ms)' })
    );

    // Save webhook
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '下游 Webhook 已保存' })
      );
    });
    expect(await screen.findByText('Media Hook')).toBeInTheDocument();

    // Toggle enable switch using accessible aria-label
    const toggle = screen.getByRole('switch', { name: '启用 Webhook Media Hook' });
    expect(toggle).toHaveAttribute('aria-checked', 'true');
    await user.click(toggle);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(2);
    });

    // Delete webhook row: cancel first, then confirm
    await user.click(screen.getByRole('button', { name: '删除 Webhook Media Hook' }));
    expect(await screen.findByText('删除下游 Webhook「Media Hook」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.getByText('Media Hook')).toBeInTheDocument();
    expect(onSaveConfig).toHaveBeenCalledTimes(2);

    await user.click(screen.getByRole('button', { name: '删除 Webhook Media Hook' }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(screen.getByText('暂无下游 Webhook')).toBeInTheDocument();
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(3);
  });

  it('supports editing an existing webhook and toggling clear_secret', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderNotifyPanel({
      config: makeConfig({ outbound_webhooks: [makeWebhook()] }),
    });

    await user.click(screen.getByRole('tab', { name: /下游业务 Webhook/ }));
    await user.click(screen.getByRole('button', { name: '编辑 / 测试' }));

    const dialog = await screen.findByRole('dialog', { name: '编辑下游 Webhook' });
    await user.click(within(dialog).getByRole('button', { name: '清除密钥' }));
    expect(within(dialog).getByRole('button', { name: '取消清除' })).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const saved = onSaveConfig.mock.calls[0][0];
    expect(saved.outbound_webhooks[0].clear_secret).toBe(true);
  });

  it('supports keyboard tab navigation across UnderlineTabs', async () => {
    const user = userEvent.setup();
    renderNotifyPanel();

    const telegramTab = screen.getByRole('tab', { name: 'Telegram' });
    const wechatTab = screen.getByRole('tab', { name: '企业微信' });
    expect(telegramTab).toHaveAttribute('aria-selected', 'true');

    await user.click(telegramTab);
    await user.keyboard('{ArrowRight}');
    expect(wechatTab).toHaveFocus();
  });

  it('isolates unsaved channel edits when toggling, editing, or deleting webhooks and reports webhook errors', async () => {
    const user = userEvent.setup();
    const initialConfig = makeConfig({
      telegram: { ...makeConfig().telegram, chat_id: 'live-chat-id' },
      outbound_webhooks: [makeWebhook({ id: 'wh-1', name: 'Hook One', enabled: true })],
    });
    const onSaveConfig = vi.fn<(next: AppConfig) => Promise<void>>(async () => {});
    const { unmount } = renderNotifyPanel({ config: initialConfig, onSaveConfig });

    // Edit Telegram Chat ID without saving
    const chatIdInput = await screen.findByRole('textbox', { name: /Chat ID/ });
    await user.clear(chatIdInput);
    await user.type(chatIdInput, 'unsaved-draft-chat');
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();

    // Switch to webhook tab and toggle webhook enabled
    await user.click(screen.getByRole('tab', { name: /下游业务 Webhook/ }));
    await user.click(screen.getByRole('switch', { name: '启用 Webhook Hook One' }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const togglePayload = onSaveConfig.mock.calls[0][0];
    expect(togglePayload.outbound_webhooks[0].enabled).toBe(false);
    expect(togglePayload.telegram.chat_id).toBe('live-chat-id');
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();

    // Edit webhook via modal
    await user.click(screen.getByRole('button', { name: '编辑 / 测试' }));
    const dialog = await screen.findByRole('dialog', { name: '编辑下游 Webhook' });
    const nameInput = within(dialog).getByLabelText(/名称/);
    await user.clear(nameInput);
    await user.type(nameInput, 'Hook Renamed');
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(2);
    });
    const editPayload = onSaveConfig.mock.calls[1][0];
    expect(editPayload.outbound_webhooks[0].name).toBe('Hook Renamed');
    expect(editPayload.telegram.chat_id).toBe('live-chat-id');
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();

    // Delete webhook with confirmation
    await user.click(screen.getByRole('button', { name: '删除 Webhook Hook Renamed' }));
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(3);
    });
    const deletePayload = onSaveConfig.mock.calls[2][0];
    expect(deletePayload.outbound_webhooks).toEqual([]);
    expect(deletePayload.telegram.chat_id).toBe('live-chat-id');
    expect(screen.getByRole('region', { name: '未保存修改操作栏' })).toBeInTheDocument();

    // Switch back to Telegram tab: unsaved edit is still preserved
    await user.click(screen.getByRole('tab', { name: 'Telegram' }));
    expect(await screen.findByRole('textbox', { name: /Chat ID/ })).toHaveValue(
      'unsaved-draft-chat'
    );

    // Saving channel config merges onto live config (preserving deleted outbound_webhooks)
    await user.click(screen.getAllByRole('button', { name: /保存配置/ })[0]);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(4);
    });
    const channelSavePayload = onSaveConfig.mock.calls[3][0];
    expect(channelSavePayload.telegram.chat_id).toBe('unsaved-draft-chat');
    expect(channelSavePayload.outbound_webhooks).toEqual([]);
    unmount();

    // Webhook toggle error reports toast via runMutation
    onSaveConfig.mockRejectedValueOnce(new Error('Webhook 保存失败'));
    const failingPanel = renderNotifyPanel({
      config: makeConfig({ outbound_webhooks: [makeWebhook({ name: 'Fail Hook' })] }),
      onSaveConfig,
    });
    await user.click(failingPanel.getByRole('tab', { name: /下游业务 Webhook/ }));
    await user.click(screen.getByRole('switch', { name: '启用 Webhook Fail Hook' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'Webhook 保存失败' })
      );
    });
  });

  it('switches Telegram presets, edits custom templates with live preview, and configures advanced topic routing', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/telegram/template/validate': () => ({
        valid: true,
        standard_errors: [],
        rich_errors: [],
        warnings: [],
        previews: [],
      }),
    });
    const { onSaveConfig } = renderNotifyPanel();

    // Switch preset to detailed and open Template Studio modal
    await user.click(await screen.findByRole('button', { name: /完整详情/ }, { timeout: 5000 }));
    await user.click(screen.getByRole('button', { name: /打开模板工作台/ }));
    const tplBox = await screen.findByLabelText<HTMLTextAreaElement>(/HTML 源码/, undefined, {
      timeout: 5000,
    });
    fireEvent.change(tplBox, {
      target: { value: `${tplBox.value}\n<p>custom-marker</p>` },
    });
    expect(tplBox.value).toContain('custom-marker');
    const applyBtn = screen.getByRole('button', { name: '应用模板' });
    await waitFor(() => {
      expect(applyBtn).not.toBeDisabled();
    });
    await user.click(applyBtn);

    // Expand advanced settings and configure default topic thread ID & aggregate window
    await user.click(screen.getByRole('button', { name: /高级发送、防抖聚合与话题路由/ }));
    await user.type(screen.getByPlaceholderText('留空发往主群'), '88');
    await user.click(screen.getByRole('switch', { name: '静默推送（无提示音）' }));

    await user.click(screen.getAllByRole('button', { name: /保存配置/ })[0]);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const saved = onSaveConfig.mock.calls[0][0];
    expect(saved.telegram.template_preset).toBe('detailed');
    const savedCustom =
      saved.telegram.custom_rich_templates?.realtime_strm ||
      saved.telegram.custom_templates?.realtime_strm ||
      '';
    expect(savedCustom).toContain('custom-marker');
    expect(saved.telegram.message_thread_id).toBe(88);
    expect(saved.telegram.disable_notification).toBe(true);
  });

  it('toggles Emby backdrop/poster style, edits inline buttons in Studio, and configures TMDB API key', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/telegram/template/validate': () => ({
        valid: true,
        standard_errors: [],
        rich_errors: [],
        warnings: [],
        previews: [],
      }),
      'POST /api/telegram/template/test': () => ({
        message: 'Telegram Rich 图文推送成功（剧集 · Rich）',
      }),
    });
    const { onSaveConfig } = renderNotifyPanel();

    await user.click(await screen.findByRole('tab', { name: 'Emby 入库' }));
    await user.click(screen.getByRole('button', { name: '竖版' }));
    await user.click(screen.getByRole('button', { name: '横版' }));

    await user.click(screen.getByRole('button', { name: /打开模板工作台/ }));
    const studio = await screen.findByRole('dialog', { name: '通知模板工作台' }, { timeout: 5000 });
    await user.click(within(studio).getByRole('tab', { name: /底部按钮/ }));

    await user.click(within(studio).getByRole('button', { name: /添加一行/ }));
    fireEvent.change(within(studio).getByLabelText('第 3 行按钮 1 文字'), {
      target: { value: '🌐 打开网盘' },
    });
    fireEvent.change(within(studio).getByLabelText('第 3 行按钮 1 链接'), {
      target: { value: 'https://example.com/drive' },
    });
    const styleBtnsSuccess = within(studio).getAllByRole('button', { name: '成功绿' });
    await user.click(styleBtnsSuccess[styleBtnsSuccess.length - 1]);
    const styleBtnsDanger = within(studio).getAllByRole('button', { name: '警示红' });
    await user.click(styleBtnsDanger[styleBtnsDanger.length - 1]);
    const fillTmdbBtns = within(studio).getAllByRole('button', { name: '填入 TMDB' });
    await user.click(fillTmdbBtns[fillTmdbBtns.length - 1]);

    const addInRowBtns = within(studio).getAllByRole('button', { name: /同行加按钮/ });
    await user.click(addInRowBtns[addInRowBtns.length - 1]);
    await user.click(within(studio).getByLabelText('删除第 3 行按钮 2'));

    // Add a 4th row and delete it via row delete, then restore preset and re-add 3rd row
    await user.click(within(studio).getByRole('button', { name: /添加一行/ }));
    const delRowBtns = within(studio).getAllByRole('button', { name: /删行/ });
    await user.click(delRowBtns[delRowBtns.length - 1]);

    await user.click(within(studio).getByRole('button', { name: '竖版' }));
    await user.click(within(studio).getByRole('button', { name: /测试 · 剧集/ }));
    await waitFor(() => {
      expect(within(studio).getByRole('button', { name: '应用模板' })).not.toBeDisabled();
    });
    await user.click(within(studio).getByRole('button', { name: '应用模板' }));

    await user.click(screen.getByRole('button', { name: /高级发送、防抖聚合与话题路由/ }));
    const tmdbInput = screen.getByPlaceholderText('留空则保持已配置密钥或跳过 TMDB');
    fireEvent.change(tmdbInput, { target: { value: 'test-tmdb-key-123' } });
    await user.click(screen.getByRole('button', { name: '清空密钥' }));
    expect(screen.getByRole('button', { name: '保存时清空' })).toBeInTheDocument();

    await user.click(screen.getAllByRole('button', { name: /保存配置/ })[0]);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const saved = onSaveConfig.mock.calls[0][0];
    expect(saved.telegram.emby_poster_style).toBe('poster');
    expect(saved.telegram.clear_tmdb_api_key).toBe(true);
    expect(saved.telegram.custom_inline_buttons?.emby_event?.length).toBe(3);
  }, 30000);

  it('isolates TelegramChannelTab chunk failure inside LazyChunkBoundary, keeps sibling tabs interactive, and recovers on retry', async () => {
    const user = userEvent.setup();
    const consoleErrorSpy = vi.spyOn(console, 'error').mockImplementation(() => {});
    let shouldFailTelegramTab = true;

    try {
      vi.resetModules();
      vi.doMock('./notify-pipelines/TelegramChannelTab', () => ({
        get TelegramChannelTab() {
          if (shouldFailTelegramTab) {
            throw new TypeError(
              'Failed to fetch dynamically imported module: TelegramChannelTab-chunk.js'
            );
          }
          return function MockTelegramChannelTab() {
            return <div data-testid="recovered-telegram-tab">Telegram 通道已恢复</div>;
          };
        },
      }));

      const [
        { NotifyPipelinesPanel: IsolatedPanel },
        { ConfirmProvider: IsolatedConfirmProvider },
        { setAppDomainsStateForTest: setIsolatedState },
      ] = await Promise.all([
        import('./notify-pipelines'),
        import('./ui/ConfirmDialog'),
        import('../stores/appDomainsStore'),
      ]);
      setIsolatedState({ config: makeConfig() });

      render(
        <IsolatedConfirmProvider>
          <IsolatedPanel />
        </IsolatedConfirmProvider>
      );

      const alert = await screen.findByRole('alert');
      expect(alert).toHaveTextContent('Telegram 通道配置 加载失败');
      expect(alert).toHaveTextContent(
        'Failed to fetch dynamically imported module: TelegramChannelTab-chunk.js'
      );

      await user.click(screen.getByRole('tab', { name: '企业微信' }));
      expect(screen.getByRole('textbox', { name: /CorpID/ })).toBeInTheDocument();
      expect(screen.queryByText('Telegram 通道配置 加载失败')).not.toBeInTheDocument();

      await user.click(screen.getByRole('tab', { name: 'Telegram' }));
      expect(await screen.findByRole('alert')).toHaveTextContent('Telegram 通道配置 加载失败');

      shouldFailTelegramTab = false;
      await user.click(screen.getByRole('button', { name: '重试加载' }));
      expect(await screen.findByTestId('recovered-telegram-tab')).toBeInTheDocument();
    } finally {
      vi.doUnmock('./notify-pipelines/TelegramChannelTab');
      vi.resetModules();
      consoleErrorSpy.mockRestore();
    }
  });

  it('enforces URL/template validation with ARIA error associations, preserves redacted secrets on save, and passes axe', async () => {
    const user = userEvent.setup();
    const { container, onSaveConfig } = renderNotifyPanel({
      config: makeConfig({
        telegram: {
          ...makeConfig().telegram,
          enabled: true,
          chat_id: '-100123456',
          bot_token: '[REDACTED]',
        },
        custom_notify: {
          ...makeConfig().custom_notify,
          enabled: true,
          method: 'POST',
          url: 'https://hooks.example.com/notify',
          headers: { Authorization: '[REDACTED]' },
          body_template: '{"text":"{{content}}"}',
        },
      }),
    });

    await screen.findByRole('textbox', { name: /Chat ID/ }, { timeout: 5000 });
    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    // Switch to Custom Notify tab and enter an unsafe URL scheme + NUL byte in body template
    await user.click(screen.getByRole('tab', { name: '自定义推送' }));
    const urlInput = screen.getByLabelText(/请求 URL/);
    await user.clear(urlInput);
    await user.type(urlInput, 'javascript:alert(1)');

    const bodyInput = screen.getByLabelText('Body 模板');
    fireEvent.change(bodyInput, { target: { value: '{"msg":"bad\u0000value"}' } });

    await user.click(screen.getAllByRole('button', { name: /保存配置/ })[0]);
    expect(onSaveConfig).not.toHaveBeenCalled();
    expect(urlInput).toHaveAttribute('aria-invalid', 'true');
    expect(urlInput).toHaveAttribute('aria-describedby');
    expect(bodyInput).toHaveAttribute('aria-invalid', 'true');
    expect(bodyInput).toHaveAttribute('aria-describedby');

    // Fix URL and use compact nested DingTalk JSON; saving normalizes redacted secrets to empty string
    await user.clear(urlInput);
    await user.type(urlInput, 'https://hooks.example.com/v2');
    fireEvent.change(bodyInput, {
      target: { value: '{"msgtype":"text","text":{"content":"{{title}}\\n{{content}}"}}' },
    });

    expect(urlInput).not.toHaveAttribute('aria-invalid', 'true');
    expect(bodyInput).not.toHaveAttribute('aria-invalid', 'true');

    await user.click(screen.getAllByRole('button', { name: /保存配置/ })[0]);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const saved = onSaveConfig.mock.calls[0][0];
    expect(saved.telegram.bot_token).toBe('');
    expect(saved.custom_notify.headers.Authorization).toBe('');
    expect(saved.custom_notify.url).toBe('https://hooks.example.com/v2');
  });
});
