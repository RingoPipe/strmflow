import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import { WeChatChannelTab } from './WeChatChannelTab';
import type { WeChatConfig } from './types';

describe('WeChatChannelTab', () => {
  it('toggles enable, edits app mode fields, switches to webhook_bot mode, and toggles event switches', async () => {
    const user = userEvent.setup();
    let latest: WeChatConfig = makeConfig().wechat;

    function Harness() {
      const [value, setValue] = useState<WeChatConfig>(latest);
      latest = value;
      return <WeChatChannelTab value={value} onChange={setValue} />;
    }

    const { container } = render(<Harness />);

    // Enable WeChat
    const enableSwitch = screen.getAllByRole('switch')[0];
    await user.click(enableSwitch);

    // App mode fields visible by default
    await user.type(screen.getByLabelText(/CorpID/), 'ww123456');
    const appSecretInput = screen.getByPlaceholderText('留空保持不变');
    expect(appSecretInput).toHaveAttribute('type', 'password');
    await user.type(appSecretInput, 'corp-secret');
    await user.type(screen.getByLabelText(/AgentId/), '1000002');
    await user.type(screen.getByLabelText('接收成员'), '@all');
    await user.type(screen.getByLabelText('API 代理地址'), 'https://qyapi.proxy.local');

    expect(screen.queryByText('Webhook Key')).not.toBeInTheDocument();

    // Switch to webhook_bot mode
    await user.selectOptions(screen.getByLabelText('接入模式'), 'webhook_bot');
    expect(screen.queryByLabelText(/CorpID/)).not.toBeInTheDocument();

    const webhookKeyInput = screen.getByPlaceholderText('留空保持不变');
    expect(webhookKeyInput).toHaveAttribute('type', 'password');
    await user.type(webhookKeyInput, 'bot-key-xyz');

    await user.click(screen.getByRole('switch', { name: '增量变更' }));
    await user.click(screen.getByRole('switch', { name: '全量任务' }));
    await user.click(screen.getByRole('switch', { name: '异常告警' }));
    await user.click(screen.getByRole('switch', { name: 'Emby 入库' }));
    await user.click(screen.getByRole('switch', { name: '系统健康告警' }));
    await user.type(screen.getByLabelText('屏蔽词过滤'), 'preview');

    expect(latest).toEqual({
      enabled: true,
      mode: 'webhook_bot',
      corpid: 'ww123456',
      appsecret: 'corp-secret',
      agentid: '1000002',
      touser: '@all',
      proxy_url: 'https://qyapi.proxy.local',
      bot_webhook_key: 'bot-key-xyz',
      notify_realtime_strm: true,
      notify_sync_task: true,
      notify_circuit_breaker: true,
      notify_emby_event: true,
      notify_system_health: false,
      filter_words: 'preview',
    });

    const previewGroup = screen.getByRole('group', { name: '企业微信预览场景' });
    expect(previewGroup).toBeInTheDocument();
    const embyPreviewBtn = screen.getByRole('button', { name: 'Emby 入库' });
    const syncPreviewBtn = screen.getByRole('button', { name: '同步播报' });
    expect(embyPreviewBtn).toHaveAttribute('aria-pressed', 'true');
    expect(syncPreviewBtn).toHaveAttribute('aria-pressed', 'false');

    await user.click(syncPreviewBtn);
    expect(embyPreviewBtn).toHaveAttribute('aria-pressed', 'false');
    expect(syncPreviewBtn).toHaveAttribute('aria-pressed', 'true');

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('updates message format, default cover/link URLs, and renders matching previews', async () => {
    const user = userEvent.setup();
    let latest: WeChatConfig = makeConfig().wechat;

    function Harness() {
      const [value, setValue] = useState<WeChatConfig>(latest);
      latest = value;
      return <WeChatChannelTab value={value} onChange={setValue} />;
    }

    render(<Harness />);

    const formatSelect = screen.getByLabelText('企业微信消息格式');
    await user.selectOptions(formatSelect, 'text');
    expect(screen.getByText(/WEB-DL 1080p/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '同步播报' }));
    expect(screen.getByText(/实时监听 · 耗时：12ms/)).toBeInTheDocument();

    await user.selectOptions(formatSelect, 'news');
    expect(screen.getByText('WeCom News Card')).toBeInTheDocument();
    expect(screen.getByText(/全量同步/)).toBeInTheDocument();

    await user.selectOptions(formatSelect, 'markdown');
    await user.click(screen.getByRole('button', { name: 'Emby 入库' }));
    expect(screen.getByText(/TMDB：209867/)).toBeInTheDocument();

    await user.type(screen.getByLabelText('默认卡片封面'), 'https://cdn.example.com/cover.jpg');
    await user.type(screen.getByLabelText('默认跳转链接'), 'https://emby.local');

    expect(latest.msg_type).toBe('markdown');
    expect(latest.default_pic_url).toBe('https://cdn.example.com/cover.jpg');
    expect(latest.default_link_url).toBe('https://emby.local');
  });
});
