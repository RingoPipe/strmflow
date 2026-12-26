import { act, renderHook } from '@testing-library/react';
import type { ReactNode } from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../../api/auth';
import { integrationsApi } from '../../api/integrations';
import { getToasts } from '../../stores/toastStore';
import { makeConfig, makeOverview } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useNotifyPipelinesState } from './useNotifyPipelinesState';

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

describe('useNotifyPipelinesState', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('validates channels on saveAll, switches to the offending tab, and clears errors on discard', async () => {
    const config = makeConfig();
    config.wechat = {
      ...config.wechat,
      enabled: true,
      mode: 'app',
      corpid: '',
      agentid: '',
    };

    const saveSpy = vi.spyOn(authApi, 'saveConfig');
    const { result } = renderHook(() => useNotifyPipelinesState(config), { wrapper });

    expect(result.current.tab).toBe('telegram');

    await act(async () => {
      await result.current.saveAll();
    });

    expect(saveSpy).not.toHaveBeenCalled();
    expect(result.current.channelErrors['wechat.corpid']).toBeTruthy();
    expect(result.current.channelErrors['wechat.agentid']).toBeTruthy();
    expect(result.current.tab).toBe('wechat');

    // Switching WeChat to webhook_bot clears corpid & agentid errors
    act(() => {
      result.current.updateWeChat({
        ...result.current.channelDraft.wechat,
        mode: 'webhook_bot',
      });
    });
    expect(result.current.channelErrors['wechat.corpid']).toBeUndefined();
    expect(result.current.channelErrors['wechat.agentid']).toBeUndefined();
    expect(result.current.isDirty).toBe(true);

    // Discard restores clean draft and clears all errors
    act(() => {
      result.current.discardChannelChanges();
    });
    expect(result.current.isDirty).toBe(false);
    expect(result.current.channelErrors).toEqual({});
  });

  it('aborts testChannel without calling the API when the selected channel has validation errors', async () => {
    const config = makeConfig();
    config.telegram = { ...config.telegram, enabled: true, chat_id: '' };

    const testSpy = vi.spyOn(integrationsApi, 'testMessageNotify');
    const { result } = renderHook(() => useNotifyPipelinesState(config), { wrapper });

    await act(async () => {
      await result.current.testChannel('telegram');
    });

    expect(testSpy).not.toHaveBeenCalled();
    expect(result.current.channelErrors['telegram.chat_id']).toBeTruthy();
    expect(result.current.testing).toBe('');
  });

  it('opens, closes, and surfaces save errors for the outbound webhook modal', async () => {
    const config = makeConfig();
    vi.spyOn(authApi, 'getOverview').mockResolvedValue(makeOverview());
    vi.spyOn(authApi, 'saveConfig').mockRejectedValue(new Error('保存失败：网络异常'));

    const { result } = renderHook(() => useNotifyPipelinesState(config), { wrapper });

    act(() => {
      result.current.openAddWebhook();
    });
    expect(result.current.editWh).not.toBeNull();

    // Close modal cleanly
    act(() => {
      result.current.closeWebhookModal();
    });
    expect(result.current.editWh).toBeNull();

    // Re-open with valid fields and trigger save failure to exercise onError toast
    act(() => {
      result.current.openAddWebhook();
    });
    act(() => {
      if (result.current.editWh) {
        result.current.setEditWh({
          ...result.current.editWh,
          item: {
            ...result.current.editWh.item,
            name: 'Webhook A',
            url: 'https://example.com/hook',
          },
        });
      }
    });

    await act(async () => {
      await result.current.saveWebhookModal();
    });

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: expect.stringContaining('网络异常') })
    );
  });

  it('guards saveAll, testChannel, and toggleWebhookEnabled against double-submit and post-unmount updates', async () => {
    const config = makeConfig();
    config.telegram = { ...config.telegram, enabled: true, chat_id: '-100123' };
    config.outbound_webhooks = [
      {
        id: 'wh-1',
        name: 'Hook 1',
        enabled: true,
        url: 'https://example.com/hook',
        timeout_seconds: 30,
        secret: '',
        format: 'native_json',
        notify_unmatched: true,
        expand_folder_delete: false,
        headers: {},
        custom_body_template: '',
        path_mappings: [],
        regex_mappings: [],
      },
    ];

    let resolveTest!: (val: { message: string }) => void;
    const testSpy = vi.spyOn(integrationsApi, 'testMessageNotify').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveTest = resolve;
        })
    );

    let resolveSave!: () => void;
    vi.spyOn(authApi, 'getOverview').mockResolvedValue(makeOverview());
    const saveSpy = vi.spyOn(authApi, 'saveConfig').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveSave = () => resolve(config);
        })
    );

    const { result, unmount } = renderHook(() => useNotifyPipelinesState(config), { wrapper });

    // Trigger testChannel twice concurrently; only one request should fire
    let p1!: Promise<void>;
    let p2!: Promise<void>;
    act(() => {
      p1 = result.current.testChannel('telegram');
      p2 = result.current.testChannel('telegram');
    });
    expect(testSpy).toHaveBeenCalledTimes(1);

    // Trigger toggleWebhookEnabled twice concurrently; only one save should fire
    let t1!: Promise<void>;
    let t2!: Promise<void>;
    act(() => {
      t1 = result.current.toggleWebhookEnabled(0, false);
      t2 = result.current.toggleWebhookEnabled(0, true);
    });
    expect(saveSpy).toHaveBeenCalledTimes(1);

    // Unmount before pending promises resolve; stale toasts must be suppressed
    const toastsBefore = getToasts().length;
    unmount();

    await act(async () => {
      resolveTest({ message: '延迟返回的测试结果' });
      resolveSave();
      await Promise.all([p1, p2, t1, t2]);
    });

    expect(getToasts().slice(toastsBefore)).not.toContainEqual(
      expect.objectContaining({ text: '延迟返回的测试结果' })
    );
  });
});
