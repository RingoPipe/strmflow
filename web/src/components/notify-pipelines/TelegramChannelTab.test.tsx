import { useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import { TelegramChannelTab } from './TelegramChannelTab';
import type { TelegramConfig } from './types';

describe('TelegramChannelTab', () => {
  it('updates enable switch, bot token masking, chat id, proxy, event switches, and filter words', async () => {
    const user = userEvent.setup();
    let latest: TelegramConfig = makeConfig().telegram;

    function Harness() {
      const [value, setValue] = useState<TelegramConfig>(latest);
      latest = value;
      return <TelegramChannelTab value={value} onChange={setValue} />;
    }

    const { container } = render(<Harness />);

    const switches = screen.getAllByRole('switch');
    // 0: 启用, 1: 使用系统代理, 2-5: event switches
    await user.click(switches[0]);
    await user.click(switches[1]);

    const tokenInput = screen.getByPlaceholderText('留空保持不变');
    expect(tokenInput).toHaveAttribute('type', 'password');
    await user.type(tokenInput, '12345:bot-token');

    await user.type(screen.getByLabelText(/Chat ID/), '-100999888');
    await user.type(screen.getByLabelText('用户白名单 ID'), '1001,1002');
    await user.type(screen.getByLabelText('屏蔽词过滤'), 'sample;trailer');

    await user.click(screen.getByRole('switch', { name: '增量变更' }));
    await user.click(screen.getByRole('switch', { name: '全量任务' }));
    await user.click(screen.getByRole('switch', { name: '异常与拦截告警' }));
    await user.click(screen.getByRole('switch', { name: 'Emby 入库' }));

    expect(latest).toEqual({
      enabled: true,
      bot_token: '12345:bot-token',
      chat_id: '-100999888',
      user_whitelist: '1001,1002',
      use_google_proxy: true,
      notify_realtime_strm: true,
      notify_sync_task: true,
      notify_circuit_breaker: true,
      notify_emby_event: true,
      filter_words: 'sample;trailer',
    });

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('switches between Rich Message, Standard Message, and Plain modes and updates preview', async () => {
    const user = userEvent.setup();
    let latest: TelegramConfig = {
      ...makeConfig().telegram,
      parse_mode: 'standard',
      template_preset: 'detailed',
    };

    function Harness() {
      const [value, setValue] = useState<TelegramConfig>(latest);
      latest = value;
      return <TelegramChannelTab value={value} onChange={setValue} />;
    }

    render(<Harness />);
    const modeSelect = screen.getByLabelText('Telegram 消息格式');

    await user.selectOptions(modeSelect, 'rich');
    expect(latest.parse_mode).toBe('rich');
    expect(screen.getByText('RICH')).toBeInTheDocument();
    expect(screen.getByRole('table')).toBeInTheDocument();

    await user.selectOptions(modeSelect, 'standard');
    expect(latest.parse_mode).toBe('standard');
    expect(screen.getByText('BOT')).toBeInTheDocument();

    await user.selectOptions(modeSelect, 'plain');
    expect(latest.parse_mode).toBe('plain');
  });
});
