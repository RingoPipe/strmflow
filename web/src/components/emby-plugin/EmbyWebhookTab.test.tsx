import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { EmbyWebhookTab } from './EmbyWebhookTab';
import type { EmbyWebhookConfig, EmbyWebhookUrlInfo } from './embyPluginTypes';

function makeWebhookCfg(overrides: Partial<EmbyWebhookConfig> = {}): EmbyWebhookConfig {
  return {
    callback_secret: '',
    push_library_new_to_notify: false,
    sync_delete_enabled: false,
    sync_delete_exclude_dirs: '',
    ...overrides,
  };
}

function makeUrlInfo(overrides: Partial<EmbyWebhookUrlInfo> = {}): EmbyWebhookUrlInfo {
  return {
    baseUrl: 'https://strm.example.com/api/webhook/emby',
    inboundUrl:
      'https://strm.example.com/api/webhook/emby?token=<已隐藏，留空保持不变，点击重置生成新密钥>',
    jellyfinBaseUrl: 'https://strm.example.com/api/webhook/jellyfin',
    jellyfinInboundUrl:
      'https://strm.example.com/api/webhook/jellyfin?token=<已隐藏，留空保持不变，点击重置生成新密钥>',
    hasVisibleSecret: false,
    ...overrides,
  };
}

describe('EmbyWebhookTab', () => {
  it('hides CopyButton when secret is hidden, rotates secret on click, and toggles notification/sync-delete switches', async () => {
    const user = userEvent.setup();
    const onChangeWebhookCfg = vi.fn();
    const onResetSecret = vi.fn();

    render(
      <EmbyWebhookTab
        webhookCfg={makeWebhookCfg()}
        webhookUrlInfo={makeUrlInfo({ hasVisibleSecret: false })}
        onChangeWebhookCfg={onChangeWebhookCfg}
        onResetSecret={onResetSecret}
      />
    );

    const urlInput = screen.getByLabelText('Emby 回调 URL');
    expect(urlInput).toHaveAttribute('readonly');
    const jfUrlInput = screen.getByLabelText('Jellyfin 回调 URL');
    expect(jfUrlInput).toHaveAttribute('readonly');
    // Only the Jellyfin JSON template copy button is visible when secret is hidden
    expect(screen.getAllByRole('button', { name: '复制' })).toHaveLength(1);
    expect(screen.queryByLabelText('排除保护关键词')).not.toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '重置密钥' }));
    expect(onResetSecret).toHaveBeenCalledTimes(1);

    const switches = screen.getAllByRole('switch');
    expect(switches).toHaveLength(2);
    await user.click(switches[0]);
    expect(onChangeWebhookCfg).toHaveBeenLastCalledWith(
      expect.objectContaining({ push_library_new_to_notify: true })
    );

    await user.click(switches[1]);
    expect(onChangeWebhookCfg).toHaveBeenLastCalledWith(
      expect.objectContaining({ sync_delete_enabled: true })
    );
  });

  it('shows CopyButton when secret is visible, copies inbound URL, renders exclude dirs field, and passes axe audit', async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    const onChangeWebhookCfg = vi.fn();
    const inboundUrl = 'https://strm.example.com/api/webhook/emby?token=abcdef123456';

    const { container } = render(
      <EmbyWebhookTab
        webhookCfg={makeWebhookCfg({
          callback_secret: 'abcdef123456',
          sync_delete_enabled: true,
          sync_delete_exclude_dirs: '收藏',
        })}
        webhookUrlInfo={makeUrlInfo({ inboundUrl, hasVisibleSecret: true })}
        onChangeWebhookCfg={onChangeWebhookCfg}
        onResetSecret={vi.fn()}
      />
    );

    const copyBtns = screen.getAllByRole('button', { name: '复制' });
    expect(copyBtns).toHaveLength(3);
    await user.click(copyBtns[0]);
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(inboundUrl);
    });

    const excludeInput = screen.getByLabelText('排除保护关键词');
    expect(excludeInput).toHaveValue('收藏');
    await user.type(excludeInput, ';纪录片');
    expect(onChangeWebhookCfg).toHaveBeenCalled();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders per-server callback URLs with copy buttons when multiple servers exist and hides copy buttons when secret is masked', async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });

    const serverUrlsVisible = [
      {
        serverId: 'emby-1',
        serverName: '主 Emby',
        enabled: true,
        inboundUrl: 'https://strm.example.com/api/webhook/emby?token=abcdef123456&server_id=emby-1',
      },
      {
        serverId: 'emby-2',
        serverName: 'Emby 从节点',
        enabled: false,
        inboundUrl: 'https://strm.example.com/api/webhook/emby?token=abcdef123456&server_id=emby-2',
      },
    ];

    const { container, rerender } = render(
      <EmbyWebhookTab
        webhookCfg={makeWebhookCfg({ callback_secret: 'abcdef123456' })}
        webhookUrlInfo={makeUrlInfo({
          inboundUrl: 'https://strm.example.com/api/webhook/emby?token=abcdef123456',
          hasVisibleSecret: true,
        })}
        serverWebhookUrls={serverUrlsVisible}
        onChangeWebhookCfg={vi.fn()}
        onResetSecret={vi.fn()}
      />
    );

    const perServerGroup = screen.getByRole('group', { name: '按服务器专属回调 URL' });
    expect(perServerGroup.tagName).toBe('FIELDSET');
    expect(screen.getByTitle('主 Emby')).toBeInTheDocument();
    expect(screen.getByLabelText('主 Emby 回调接收 URL')).toHaveValue(
      serverUrlsVisible[0].inboundUrl
    );
    expect(screen.getByLabelText('Emby 从节点 回调接收 URL')).toHaveValue(
      serverUrlsVisible[1].inboundUrl
    );
    expect(screen.getByText('已启用')).toBeInTheDocument();
    expect(screen.getByText('已停用')).toBeInTheDocument();

    const copyButtons = screen.getAllByRole('button', { name: '复制' });
    // Emby URL + Jellyfin URL + Jellyfin JSON template + 2 per-server URLs
    expect(copyButtons).toHaveLength(5);
    await user.click(copyButtons[4]);
    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith(serverUrlsVisible[1].inboundUrl);
    });

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);

    rerender(
      <EmbyWebhookTab
        webhookCfg={makeWebhookCfg({ callback_secret: '' })}
        webhookUrlInfo={makeUrlInfo({ hasVisibleSecret: false })}
        serverWebhookUrls={[
          {
            serverId: 'emby-1',
            serverName: '主 Emby',
            enabled: true,
            inboundUrl:
              'https://strm.example.com/api/webhook/emby?token=<已隐藏，留空保持不变，点击重置生成新密钥>&server_id=emby-1',
          },
          {
            serverId: 'emby-2',
            serverName: '',
            enabled: true,
            inboundUrl:
              'https://strm.example.com/api/webhook/emby?token=<已隐藏，留空保持不变，点击重置生成新密钥>&server_id=emby-2',
          },
        ]}
        onChangeWebhookCfg={vi.fn()}
        onResetSecret={vi.fn()}
      />
    );

    expect(screen.getByRole('group', { name: '按服务器专属回调 URL' }).tagName).toBe('FIELDSET');
    expect(screen.getByLabelText('emby-2 回调接收 URL')).toBeInTheDocument();
    // Only the static Jellyfin JSON template copy button remains when secret is masked
    expect(screen.getAllByRole('button', { name: '复制' })).toHaveLength(1);
  });
});
