import { useState } from 'react';
import { fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { TelegramConfig } from '../types';
import {
  clampEmbyAggregateWindowSecs,
  hasConfiguredAdvancedRouting,
  parseOptionalThreadId,
} from './advanced-routing/advancedRoutingHelpers';
import {
  TelegramAdvancedRoutingSection,
  type TelegramAdvancedRoutingSectionProps,
} from './TelegramAdvancedRoutingSection';

describe('advancedRoutingHelpers', () => {
  it('detects whether advanced routing has non-default configuration', () => {
    const empty = {
      apiBaseUrl: '   ',
      messageThreadId: null,
      disableNotification: false,
      protectContent: false,
      categoryRoutes: {},
    };
    expect(hasConfiguredAdvancedRouting(empty)).toBe(false);
    expect(hasConfiguredAdvancedRouting({ ...empty, apiBaseUrl: 'https://tg.example.com' })).toBe(
      true
    );
    expect(hasConfiguredAdvancedRouting({ ...empty, messageThreadId: 12 })).toBe(true);
    expect(hasConfiguredAdvancedRouting({ ...empty, disableNotification: true })).toBe(true);
    expect(hasConfiguredAdvancedRouting({ ...empty, protectContent: true })).toBe(true);
    expect(
      hasConfiguredAdvancedRouting({
        ...empty,
        categoryRoutes: { realtime_strm: { chat_id: '-1001' } },
      })
    ).toBe(true);
  });

  it('parses optional topic thread IDs and clamps Emby aggregate window seconds', () => {
    expect(parseOptionalThreadId('')).toBeNull();
    expect(parseOptionalThreadId('   ')).toBeNull();
    expect(parseOptionalThreadId('abc')).toBeNull();
    expect(parseOptionalThreadId('12.5')).toBeNull();
    expect(parseOptionalThreadId('Infinity')).toBeNull();
    expect(parseOptionalThreadId('42')).toBe(42);

    expect(clampEmbyAggregateWindowSecs('')).toBe(0);
    expect(clampEmbyAggregateWindowSecs('abc')).toBe(0);
    expect(clampEmbyAggregateWindowSecs('Infinity')).toBe(0);
    expect(clampEmbyAggregateWindowSecs('-5')).toBe(0);
    expect(clampEmbyAggregateWindowSecs('12.9')).toBe(12);
    expect(clampEmbyAggregateWindowSecs('12')).toBe(12);
    expect(clampEmbyAggregateWindowSecs('99')).toBe(30);
  });
});

describe('TelegramAdvancedRoutingSection', () => {
  it('auto-expands when advanced fields are configured and updates delivery fields, switches, and routes', async () => {
    const user = userEvent.setup();
    const onPatch = vi.fn();
    const onUpdateRoute = vi.fn();

    function Harness(initial: Partial<TelegramAdvancedRoutingSectionProps>) {
      const [config, setConfig] = useState<Partial<TelegramConfig>>({
        api_base_url: initial.apiBaseUrl ?? 'https://proxy.example.com',
        message_thread_id: initial.messageThreadId ?? 7,
        emby_aggregate_window_secs: initial.embyAggregateWindowSecs ?? 5,
        tmdb_api_key: initial.tmdbApiKey ?? '',
        clear_tmdb_api_key: initial.clearTmdbApiKey ?? false,
        enable_inline_buttons: initial.enableInlineButtons ?? true,
        disable_notification: initial.disableNotification ?? false,
        protect_content: initial.protectContent ?? false,
        category_routes: initial.categoryRoutes ?? {},
      });

      return (
        <TelegramAdvancedRoutingSection
          apiBaseUrl={config.api_base_url ?? ''}
          messageThreadId={config.message_thread_id}
          embyAggregateWindowSecs={config.emby_aggregate_window_secs ?? 5}
          tmdbApiKey={config.tmdb_api_key ?? ''}
          clearTmdbApiKey={Boolean(config.clear_tmdb_api_key)}
          enableInlineButtons={config.enable_inline_buttons !== false}
          disableNotification={Boolean(config.disable_notification)}
          protectContent={Boolean(config.protect_content)}
          categoryRoutes={config.category_routes ?? {}}
          onPatch={(patch) => {
            onPatch(patch);
            setConfig((prev) => ({ ...prev, ...patch }));
          }}
          onUpdateRoute={(cat, patch) => {
            onUpdateRoute(cat, patch);
            setConfig((prev) => ({
              ...prev,
              category_routes: {
                ...prev.category_routes,
                [cat]: { ...prev.category_routes?.[cat], ...patch },
              },
            }));
          }}
        />
      );
    }

    render(<Harness />);

    const disclosure = screen.getByRole('button', { name: /高级发送、防抖聚合与话题路由/ });
    expect(disclosure).toHaveAttribute('aria-expanded', 'true');

    const apiInput = screen.getByPlaceholderText('https://api.telegram.org');
    fireEvent.change(apiInput, { target: { value: 'https://api.custom.dev' } });
    expect(onPatch).toHaveBeenLastCalledWith({ api_base_url: 'https://api.custom.dev' });

    const defaultTopicInput = screen.getByPlaceholderText('留空发往主群');
    fireEvent.change(defaultTopicInput, { target: { value: '' } });
    expect(onPatch).toHaveBeenLastCalledWith({ message_thread_id: null });
    fireEvent.change(defaultTopicInput, { target: { value: '108' } });
    expect(onPatch).toHaveBeenLastCalledWith({ message_thread_id: 108 });

    const windowInput = screen.getByLabelText('Emby 聚合窗口 (秒)');
    fireEvent.change(windowInput, { target: { value: '45' } });
    expect(onPatch).toHaveBeenLastCalledWith({ emby_aggregate_window_secs: 30 });

    const tmdbInput = screen.getByPlaceholderText('留空则保持已配置密钥或跳过 TMDB');
    fireEvent.change(tmdbInput, { target: { value: 'tmdb-secret' } });
    expect(onPatch).toHaveBeenLastCalledWith({
      tmdb_api_key: 'tmdb-secret',
      clear_tmdb_api_key: false,
    });

    const clearBtn = screen.getByRole('button', { name: '清空密钥' });
    expect(clearBtn).toHaveAttribute('aria-pressed', 'false');
    await user.click(clearBtn);
    expect(onPatch).toHaveBeenLastCalledWith({
      tmdb_api_key: '',
      clear_tmdb_api_key: true,
    });
    const activeClearBtn = screen.getByRole('button', { name: '保存时清空' });
    expect(activeClearBtn).toBeInTheDocument();
    expect(activeClearBtn).toHaveAttribute('aria-pressed', 'true');

    await user.click(screen.getByRole('switch', { name: '底部内联跳转按钮' }));
    expect(onPatch).toHaveBeenLastCalledWith({ enable_inline_buttons: false });

    await user.click(screen.getByRole('switch', { name: '静默推送（无提示音）' }));
    expect(onPatch).toHaveBeenLastCalledWith({ disable_notification: true });

    await user.click(screen.getByRole('switch', { name: '内容保护（禁止转发）' }));
    expect(onPatch).toHaveBeenLastCalledWith({ protect_content: true });

    const chatInput = screen.getByLabelText('实时同步 专属 Chat ID');
    fireEvent.change(chatInput, { target: { value: '-100888' } });
    expect(onUpdateRoute).toHaveBeenLastCalledWith('realtime_strm', { chat_id: '-100888' });

    const topicInput = screen.getByLabelText('实时同步 专属 Topic ID');
    fireEvent.change(topicInput, { target: { value: '99' } });
    expect(onUpdateRoute).toHaveBeenLastCalledWith('realtime_strm', { message_thread_id: 99 });
    fireEvent.change(topicInput, { target: { value: '' } });
    expect(onUpdateRoute).toHaveBeenLastCalledWith('realtime_strm', { message_thread_id: null });
  });
});
