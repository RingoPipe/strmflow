import type { ReactNode } from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { AppConfig, EmbyServerConfig } from '../../types';
import { installFetchRouter, jsonResponse, makeConfig } from '../../test/fixtures';
import { ConfirmProvider } from '../UiPrimitives';
import { useEmbyPluginState } from './useEmbyPluginState';

function makeServer(overrides: Partial<EmbyServerConfig> = {}): EmbyServerConfig {
  return {
    id: 'emby-1',
    name: '主 Emby',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: 'https://emby.example.com',
    api_key: 'secret-key',
    time_delay: 2,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: false,
    path_mappings: [],
    ...overrides,
  };
}

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

describe('useEmbyPluginState', () => {
  it('handles adding, validating, editing, toggling, and saving Emby servers', async () => {
    const config = makeConfig({ emby_servers: [] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});
    const notify = vi.fn();

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig, notify }), {
      wrapper,
    });

    expect(result.current.tab).toBe('servers');
    expect(result.current.editSrv).toBeNull();

    // Open add modal
    act(() => {
      result.current.openAddServer();
    });
    expect(result.current.editSrv?.idx).toBe(-1);
    expect(result.current.editSrv?.item.name).toBe('主 Emby');

    // Validation fails when api_key is empty
    await act(async () => {
      await result.current.saveServer();
    });
    expect(notify).toHaveBeenCalledWith('error', '请填写名称、内网地址与 API Key');
    expect(onSaveConfig).not.toHaveBeenCalled();

    // Fill api_key and save
    act(() => {
      result.current.updateEditingServer({
        ...result.current.editSrv!.item,
        api_key: 'valid-key',
      });
    });

    await act(async () => {
      await result.current.saveServer();
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    expect(onSaveConfig.mock.calls[0][0].emby_servers).toHaveLength(1);
    expect(notify).toHaveBeenCalledWith('success', 'Emby 服务器已保存');
    expect(result.current.editSrv).toBeNull();

    // Open edit modal and close without saving
    const existing = makeServer();
    act(() => {
      result.current.openEditServer(0, existing);
    });
    expect(result.current.editSrv?.idx).toBe(0);
    expect(result.current.editSrv?.item).toEqual(existing);
    expect(result.current.editSrv?.item).not.toBe(existing);

    act(() => {
      result.current.closeServerModal();
    });
    expect(result.current.editSrv).toBeNull();
  });

  it('toggles server enabled state and tests connection inline and in modal', async () => {
    const server = makeServer();
    const config = makeConfig({ emby_servers: [server] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});
    const notify = vi.fn();
    let shouldFail = false;

    installFetchRouter({
      'POST /api/emby/test': () => {
        if (shouldFail) {
          return jsonResponse({ error: '连接超时' }, 502);
        }
        return {
          server_name: 'Home Emby',
          version: '4.8.10',
          operating_system: 'Linux',
          libraries: [{ item_id: 'lib-1', name: 'Movies', locations: ['/mnt/strm/Movies'] }],
        };
      },
    });

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig, notify }), {
      wrapper,
    });

    // Toggle enabled
    await act(async () => {
      await result.current.toggleServerEnabled(0, server, false);
    });
    expect(onSaveConfig).toHaveBeenCalledWith(
      expect.objectContaining({
        emby_servers: [expect.objectContaining({ id: 'emby-1', enabled: false })],
      })
    );

    // Inline test success
    await act(async () => {
      await result.current.testServerInline(server);
    });
    expect(notify).toHaveBeenCalledWith('success', 'Home Emby v4.8.10 (1 个媒体库)');

    // Modal test no-op when editSrv is null
    await act(async () => {
      await result.current.testEditingServer();
    });
    expect(result.current.testInfo).toBeNull();

    // Modal test success populates testInfo
    act(() => {
      result.current.openEditServer(0, server);
    });
    await act(async () => {
      await result.current.testEditingServer();
    });
    expect(result.current.testInfo?.server_name).toBe('Home Emby');
    expect(notify).toHaveBeenCalledWith('success', '连接成功: Home Emby v4.8.10');

    // API error notifies error
    shouldFail = true;
    await act(async () => {
      await result.current.testServerInline(server);
      await result.current.testEditingServer();
    });
    expect(notify).toHaveBeenCalledWith('error', '连接超时');
  });

  it('guards server deletion with confirmDialog and supports jumpToForceRefresh + runForceRefresh', async () => {
    const user = userEvent.setup();
    const server = makeServer();
    const config = makeConfig({ emby_servers: [server] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});
    const notify = vi.fn();

    installFetchRouter({
      'POST /api/emby/force-refresh': () => ({
        results: ['[OK] refreshed /mnt/strm/Movies'],
      }),
    });

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig, notify }), {
      wrapper,
    });

    // Cancel deletion
    let deletePromise: Promise<void> | undefined;
    act(() => {
      deletePromise = result.current.deleteServer(0, server);
    });
    await user.click(await screen.findByRole('button', { name: '取消' }));
    await act(async () => {
      await deletePromise;
    });
    expect(onSaveConfig).not.toHaveBeenCalled();

    // Confirm deletion
    act(() => {
      deletePromise = result.current.deleteServer(0, server);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise;
    });
    expect(onSaveConfig).toHaveBeenCalledWith(expect.objectContaining({ emby_servers: [] }));

    // Empty path validation on force refresh
    await act(async () => {
      await result.current.runForceRefresh();
    });
    expect(notify).toHaveBeenCalledWith('error', '请填写刷新路径');

    // Jump from library location switches tab and populates server + path
    act(() => {
      result.current.openEditServer(0, server);
    });
    act(() => {
      result.current.jumpToForceRefresh('emby-1', '/mnt/strm/Movies');
    });
    expect(result.current.tab).toBe('refresh');
    expect(result.current.editSrv).toBeNull();
    expect(result.current.forceServerId).toBe('emby-1');
    expect(result.current.forcePath).toBe('/mnt/strm/Movies');

    // Run force refresh
    await act(async () => {
      await result.current.runForceRefresh();
    });
    expect(result.current.forcing).toBe(false);
    expect(result.current.forceLogs).toEqual(['[OK] refreshed /mnt/strm/Movies']);
    expect(notify).toHaveBeenCalledWith('success', '已下发刷新指令');
  });

  it('rotates webhook secret, tracks dirty state, resets draft, and handles save success/error', async () => {
    const config = makeConfig({
      server: { ...makeConfig().server, public_url: 'https://strm.example.com' },
    });
    let failSave = false;
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {
      if (failSave) throw new Error('保存失败');
    });
    const notify = vi.fn();

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig, notify }), {
      wrapper,
    });

    expect(result.current.isWebhookDirty).toBe(false);
    expect(result.current.webhookUrlInfo.hasVisibleSecret).toBe(false);

    // Rotate secret
    act(() => {
      result.current.resetWebhookSecret();
    });
    expect(result.current.isWebhookDirty).toBe(true);
    expect(result.current.webhookCfg.callback_secret).toMatch(/^[0-9a-f]{32}$/);
    expect(result.current.webhookUrlInfo.hasVisibleSecret).toBe(true);
    expect(result.current.webhookUrlInfo.inboundUrl).toContain(
      result.current.webhookCfg.callback_secret
    );

    // Save error
    failSave = true;
    await act(async () => {
      await result.current.saveWebhookConfig();
    });
    expect(notify).toHaveBeenCalledWith('error', '保存失败');
    expect(result.current.savingWebhook).toBe(false);

    // Save success
    failSave = false;
    await act(async () => {
      await result.current.saveWebhookConfig();
    });
    await waitFor(() => {
      expect(notify).toHaveBeenCalledWith('success', 'Emby Webhook 配置已保存');
    });

    // Reset draft restores original config
    act(() => {
      result.current.resetWebhookDraft();
    });
    expect(result.current.webhookCfg).toEqual(config.emby_webhook);
    expect(result.current.isWebhookDirty).toBe(false);
  });

  it('catches errors from toggleServerEnabled and deleteServer and notifies error toast', async () => {
    const user = userEvent.setup();
    const server = makeServer();
    const config = makeConfig({ emby_servers: [server] });
    const onSaveConfig = vi
      .fn<(next: AppConfig) => Promise<void>>()
      .mockRejectedValueOnce(new Error('切换 Emby 失败'))
      .mockRejectedValueOnce(new Error('删除 Emby 失败'));
    const notify = vi.fn();

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig, notify }), {
      wrapper,
    });

    await act(async () => {
      await result.current.toggleServerEnabled(0, server, false);
    });
    expect(notify).toHaveBeenCalledWith('error', '切换 Emby 失败');

    let deletePromise: Promise<void> | undefined;
    act(() => {
      deletePromise = result.current.deleteServer(0, server);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise;
    });
    expect(notify).toHaveBeenCalledWith('error', '删除 Emby 失败');
  });
});
