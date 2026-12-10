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

    const urlInput = screen.getByLabelText('回调接收 URL');
    expect(urlInput).toHaveAttribute('readonly');
    expect(screen.queryByRole('button', { name: '复制' })).not.toBeInTheDocument();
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

    const copyBtn = screen.getByRole('button', { name: '复制' });
    await user.click(copyBtn);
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
});
