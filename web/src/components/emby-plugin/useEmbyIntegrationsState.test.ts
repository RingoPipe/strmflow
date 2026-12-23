import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
import { getToasts, resetToastStore } from '../../stores/toastStore';
import { makeConfig } from '../../test/fixtures';
import type { AppConfig } from '../../types/config';
import { useEmbyIntegrationsState } from './useEmbyIntegrationsState';

describe('useEmbyIntegrationsState', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    resetToastStore();
  });

  it('saves single-dirty webhook or MoviePilot drafts and handles combined save errors', async () => {
    const config = makeConfig();
    const onSaveConfig = vi
      .fn<(next: AppConfig) => Promise<void>>()
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce(undefined)
      .mockRejectedValueOnce(new Error('组合保存失败'));

    const { result } = renderHook(() => useEmbyIntegrationsState({ config, onSaveConfig }));

    // No-op when neither draft is dirty
    await act(async () => {
      await result.current.saveAllDirtyConfigs();
    });
    expect(onSaveConfig).not.toHaveBeenCalled();

    // Only webhook dirty
    act(() => {
      result.current.resetWebhookSecret();
    });
    expect(result.current.unsavedChangesMessage).toBe('Webhook 回调配置有未保存的修改');
    await act(async () => {
      await result.current.saveAllDirtyConfigs();
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Emby Webhook 配置已保存' })
    );

    // Only MoviePilot dirty
    resetToastStore();
    act(() => {
      result.current.resetWebhookDraft();
      result.current.setMpCfg((prev) => ({ ...prev, host: 'http://mp.only:3000' }));
    });
    expect(result.current.unsavedChangesMessage).toBe('MoviePilot 联动配置有未保存的修改');
    await act(async () => {
      await result.current.saveAllDirtyConfigs();
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(2);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '识别模板与 MoviePilot 配置已保存' })
    );

    // Combined dirty save error resets saving flags and notifies error
    resetToastStore();
    act(() => {
      result.current.resetWebhookSecret();
      result.current.setMpCfg((prev) => ({ ...prev, host: 'http://mp.both:3000' }));
    });
    await act(async () => {
      await result.current.saveAllDirtyConfigs();
    });
    expect(result.current.savingWebhook).toBe(false);
    expect(result.current.savingMp).toBe(false);
    expect(result.current.savingUnsavedChanges).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '组合保存失败' })
    );
  });

  it('notifies errors for MoviePilot save, connection test, template sync, and parse test', async () => {
    const config = makeConfig();
    const onSaveConfig = vi
      .fn<(next: AppConfig) => Promise<void>>()
      .mockRejectedValue(new Error('MP 保存失败'));

    vi.spyOn(integrationsApi, 'testMoviePilot').mockRejectedValue(new Error('连接拒绝'));
    vi.spyOn(integrationsApi, 'syncMoviePilotTemplates').mockRejectedValue(new Error('同步拒绝'));
    vi.spyOn(integrationsApi, 'testMoviePilotParse').mockRejectedValue(new Error('解析失败'));

    const { result } = renderHook(() => useEmbyIntegrationsState({ config, onSaveConfig }));

    await act(async () => {
      await result.current.saveMpConfig();
      await result.current.testMpConnection();
      await result.current.syncMpTemplates();
      await result.current.testMpParse('Movie.2025.mkv', 'movie');
    });

    expect(result.current.savingMp).toBe(false);
    expect(getToasts()).toEqual(
      expect.arrayContaining([
        expect.objectContaining({ type: 'error', text: 'MP 保存失败' }),
        expect.objectContaining({ type: 'error', text: '连接拒绝' }),
        expect.objectContaining({ type: 'error', text: '同步拒绝' }),
        expect.objectContaining({ type: 'error', text: '解析失败' }),
      ])
    );
  });
});
