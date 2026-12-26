import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { getToasts, resetToastStore } from '../../stores/toastStore';
import { makeConfig } from '../../test/fixtures';
import type { AppConfig } from '../../types/config';
import { useEmbyWebhookState } from './useEmbyWebhookState';

describe('useEmbyWebhookState', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    resetToastStore();
  });

  it('derives webhook URLs, rotates secret, resets draft, and handles save success and failure', async () => {
    const config = makeConfig({
      server: { ...makeConfig().server, public_url: 'https://strm.example.com' },
    });
    const onSaveConfig = vi
      .fn<(next: AppConfig) => Promise<void>>()
      .mockRejectedValueOnce(new Error('Webhook 保存异常'))
      .mockResolvedValueOnce(undefined);

    const { result } = renderHook(() => useEmbyWebhookState({ config, onSaveConfig }));

    expect(result.current.isWebhookDirty).toBe(false);
    expect(result.current.webhookUrlInfo.hasVisibleSecret).toBe(false);
    expect(result.current.serverWebhookUrls).toEqual([]);

    act(() => {
      result.current.resetWebhookSecret();
    });
    expect(result.current.isWebhookDirty).toBe(true);
    expect(result.current.webhookCfg.callback_secret).toMatch(/^[0-9a-f]{32}$/);
    expect(result.current.webhookUrlInfo.hasVisibleSecret).toBe(true);

    // Save error notifies and clears saving flag
    await act(async () => {
      await result.current.saveWebhookConfig();
    });
    expect(result.current.savingWebhook).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'Webhook 保存异常' })
    );

    // Save success notifies and persists webhook config
    resetToastStore();
    await act(async () => {
      await result.current.saveWebhookConfig();
    });
    expect(result.current.savingWebhook).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Emby Webhook 配置已保存' })
    );

    // Reset restores initial config
    act(() => {
      result.current.resetWebhookDraft();
    });
    expect(result.current.webhookCfg).toEqual(config.emby_webhook);
    expect(result.current.isWebhookDirty).toBe(false);
  });
});
