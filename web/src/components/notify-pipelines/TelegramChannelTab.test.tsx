import { type ComponentProps, useState } from 'react';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeConfig } from '../../test/fixtures';
import { TelegramChannelTab } from './TelegramChannelTab';
import type { TelegramConfig } from './types';

let previewRenderCount = 0;
const highlightSpy = vi.fn();

vi.mock('./TelegramRichPreview', async () => {
  const actual =
    await vi.importActual<typeof import('./TelegramRichPreview')>('./TelegramRichPreview');
  const RealPreview = actual.TelegramRichPreview;
  function TrackedTelegramRichPreview(props: ComponentProps<typeof RealPreview>) {
    previewRenderCount += 1;
    return <RealPreview {...props} />;
  }
  return {
    ...actual,
    TelegramRichPreview: TrackedTelegramRichPreview,
  };
});

vi.mock('./telegramCodeHighlight', async () => {
  const actual =
    await vi.importActual<typeof import('./telegramCodeHighlight')>('./telegramCodeHighlight');
  return {
    ...actual,
    highlightTelegramTemplate: (code: string) => {
      highlightSpy(code);
      return actual.highlightTelegramTemplate(code);
    },
  };
});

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

    await user.type(screen.getByRole('textbox', { name: /Chat ID/ }), '-100999888');
    await user.type(screen.getByLabelText('用户白名单 ID'), '1001,1002');
    await user.type(screen.getByLabelText('屏蔽词过滤'), 'sample;trailer');

    await user.click(screen.getByRole('switch', { name: '增量变更' }));
    await user.click(screen.getByRole('switch', { name: '全量任务' }));
    await user.click(screen.getByRole('switch', { name: '异常与拦截告警' }));
    await user.click(screen.getByRole('switch', { name: 'Emby 入库' }));
    await user.click(screen.getByRole('switch', { name: '系统健康告警' }));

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
      notify_system_health: false,
      filter_words: 'sample;trailer',
    });

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('switches between Rich and Standard modes and manages saved custom templates', async () => {
    const user = userEvent.setup();
    let latest: TelegramConfig = {
      ...makeConfig().telegram,
      parse_mode: 'standard',
      template_preset: 'detailed',
      saved_templates: [
        {
          id: 'tpl-1',
          name: '我的追番卡片',
          event: 'realtime_strm',
          standard_template: '<b>自定义普通</b>',
          rich_html: '<p><b>自定义富卡片</b></p>',
        },
      ],
    };

    function Harness() {
      const [value, setValue] = useState<TelegramConfig>(latest);
      latest = value;
      return <TelegramChannelTab value={value} onChange={setValue} />;
    }

    render(<Harness />);

    expect(screen.queryByText(/纯文本/)).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Rich 富文本（推荐）' }));
    expect(latest.parse_mode).toBe('rich');
    expect(screen.getByText('Rich')).toBeInTheDocument();
    expect(screen.getByRole('table')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '普通消息（HTML）' }));
    expect(latest.parse_mode).toBe('standard');
    expect(screen.getByText('HTML')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '我的追番卡片' }));
    expect(latest.active_template_ids?.realtime_strm).toBe('tpl-1');
    expect(latest.custom_rich_templates?.realtime_strm).toBe('<p><b>自定义富卡片</b></p>');

    await user.click(screen.getByRole('button', { name: '复制模板 我的追番卡片' }));
    expect(latest.saved_templates?.length).toBe(2);

    await user.click(screen.getByRole('button', { name: '删除模板 我的追番卡片' }));
    expect(latest.saved_templates?.length).toBe(1);
    expect(latest.active_template_ids?.realtime_strm).toBeUndefined();
  });

  it('exposes accessible tabs, disclosure, scenario toggles, focusable preview, and restores focus from Studio modal', async () => {
    const user = userEvent.setup();

    function Harness() {
      const [value, setValue] = useState<TelegramConfig>(makeConfig().telegram);
      return <TelegramChannelTab value={value} onChange={setValue} />;
    }

    render(<Harness />);

    const realtimeTab = screen.getByRole('tab', { name: '实时同步' });
    const syncTaskTab = screen.getByRole('tab', { name: '全量任务' });
    expect(realtimeTab).toHaveAttribute('aria-selected', 'true');
    expect(syncTaskTab).toHaveAttribute('aria-selected', 'false');

    await user.click(syncTaskTab);
    expect(syncTaskTab).toHaveAttribute('aria-selected', 'true');
    expect(realtimeTab).toHaveAttribute('aria-selected', 'false');

    const previewCode = screen.getByLabelText(/当前源码速览/);
    expect(previewCode).toHaveAttribute('tabindex', '0');

    const scenarioGroup = screen.getByRole('group', { name: '预览场景' });
    const scenarioButtons = scenarioGroup.querySelectorAll('button');
    expect(scenarioButtons.length).toBeGreaterThan(1);
    expect(scenarioButtons[0]).toHaveAttribute('aria-pressed', 'true');
    expect(scenarioButtons[1]).toHaveAttribute('aria-pressed', 'false');
    await user.click(scenarioButtons[1]);
    expect(scenarioButtons[1]).toHaveAttribute('aria-pressed', 'true');

    const advancedDisclosure = screen.getByRole('button', { name: /高级发送、防抖聚合与话题路由/ });
    expect(advancedDisclosure).toHaveAttribute('aria-expanded', 'false');
    await user.click(advancedDisclosure);
    expect(advancedDisclosure).toHaveAttribute('aria-expanded', 'true');

    const openStudioBtn = screen.getByRole('button', { name: '打开模板工作台' });
    await user.click(openStudioBtn);
    const dialog = await screen.findByRole('dialog', { name: '通知模板工作台' }, { timeout: 5000 });
    expect(dialog).toBeInTheDocument();
    expect(dialog.contains(document.activeElement)).toBe(true);

    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog', { name: '通知模板工作台' })).not.toBeInTheDocument();
    expect(document.activeElement).toBe(openStudioBtn);
  });

  it('does not re-render TelegramRichPreview or re-run highlightTelegramTemplate when editing credentials, filter words, or category routes', async () => {
    const user = userEvent.setup();
    let latest: TelegramConfig = makeConfig().telegram;

    function Harness() {
      const [value, setValue] = useState<TelegramConfig>(latest);
      latest = value;
      return <TelegramChannelTab value={value} onChange={setValue} />;
    }

    render(<Harness />);

    // Wait for async mock scenarios to populate the initial preview before measuring.
    expect(await screen.findByText('Rich')).toBeInTheDocument();

    const rendersBefore = previewRenderCount;
    const highlightsBefore = highlightSpy.mock.calls.length;

    await user.type(screen.getByPlaceholderText('留空保持不变'), '999:token');
    await user.type(screen.getByRole('textbox', { name: /Chat ID/ }), '-100555');
    await user.type(screen.getByLabelText('屏蔽词过滤'), 'trailer');

    await user.click(screen.getByRole('button', { name: /高级发送、防抖聚合与话题路由/ }));
    await user.type(screen.getByLabelText('实时同步 专属 Chat ID'), '-100777');
    await user.type(screen.getByLabelText('实时同步 专属 Topic ID'), '42');

    expect(latest.bot_token).toBe('999:token');
    expect(latest.chat_id).toBe('-100555');
    expect(latest.filter_words).toBe('trailer');
    expect(latest.category_routes?.realtime_strm).toEqual({
      chat_id: '-100777',
      message_thread_id: 42,
    });

    expect(previewRenderCount).toBe(rendersBefore);
    expect(highlightSpy.mock.calls.length).toBe(highlightsBefore);
  });
});
