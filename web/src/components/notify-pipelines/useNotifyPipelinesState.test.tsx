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
});
