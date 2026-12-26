import type { ReactNode } from 'react';
import { act, renderHook, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
import { getToasts, resetToastStore } from '../../stores/toastStore';
import { makeConfig } from '../../test/fixtures';
import type { AppConfig, EmbyServerConfig } from '../../types/config';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useEmbyServersState } from './useEmbyServersState';

function makeServer(overrides: Partial<EmbyServerConfig> = {}): EmbyServerConfig {
  return {
    id: 'emby-1',
    name: '主 Emby',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: '',
    api_key: 'secret-key',
    time_delay: 1,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: true,
    path_mappings: [],
    ...overrides,
  };
}

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

describe('useEmbyServersState', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    resetToastStore();
  });

  it('ignores updateEditingServer when no modal is open and saves a valid new server', async () => {
    const config = makeConfig({ emby_servers: [] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});
    const onServerDeleted = vi.fn();

    const { result } = renderHook(
      () => useEmbyServersState({ config, onSaveConfig, onServerDeleted }),
      { wrapper }
    );

    // No-op when editSrv is null
    act(() => {
      result.current.updateEditingServer(makeServer());
    });
    expect(result.current.editSrv).toBeNull();

    // Open add modal, update item, and save
    act(() => {
      result.current.openAddServer();
    });
    expect(result.current.editSrv?.idx).toBe(-1);

    act(() => {
      result.current.updateEditingServer({
        ...result.current.editSrv!.item,
        api_key: 'new-key',
      });
    });

    await act(async () => {
      await result.current.saveServer();
    });
    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    expect(result.current.editSrv).toBeNull();
    expect(result.current.testInfo).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Emby 服务器已保存' })
    );
  });

  it('tests inline and modal server connections and handles errors', async () => {
    const server = makeServer();
    const config = makeConfig({ emby_servers: [server] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});
    const onServerDeleted = vi.fn();

    vi.spyOn(integrationsApi, 'testEmbyServer')
      .mockResolvedValueOnce({
        server_name: 'Media Emby',
        version: '4.8.11',
        operating_system: 'Linux',
        libraries: [{ item_id: 'l1', name: 'Anime', locations: ['/mnt/anime'] }],
      })
      .mockRejectedValueOnce(new Error('无法连接'));

    const { result } = renderHook(
      () => useEmbyServersState({ config, onSaveConfig, onServerDeleted }),
      { wrapper }
    );

    await act(async () => {
      await result.current.testServerInline(server);
    });
    expect(result.current.testingServerId).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Media Emby v4.8.11 (1 个媒体库)' })
    );

    act(() => {
      result.current.openEditServer(0, server);
    });
    await act(async () => {
      await result.current.testEditingServer();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '无法连接' })
    );
  });

  it('calls onServerDeleted only when deletion is confirmed and save succeeds', async () => {
    const user = userEvent.setup();
    const server = makeServer({ id: 'emby-del', name: '待删服务器' });
    const config = makeConfig({ emby_servers: [server] });
    const onSaveConfig = vi
      .fn<(next: AppConfig) => Promise<void>>()
      .mockRejectedValueOnce(new Error('保存失败'))
      .mockResolvedValueOnce(undefined);
    const onServerDeleted = vi.fn();

    const { result } = renderHook(
      () => useEmbyServersState({ config, onSaveConfig, onServerDeleted }),
      { wrapper }
    );

    // Confirmed delete fails during save -> onServerDeleted not called
    let deletePromise: Promise<void> | undefined;
    act(() => {
      deletePromise = result.current.deleteServer(0, server);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise;
    });
    expect(onServerDeleted).not.toHaveBeenCalled();

    // Confirmed delete succeeds -> onServerDeleted called with server id
    act(() => {
      deletePromise = result.current.deleteServer(0, server);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise;
    });
    expect(onServerDeleted).toHaveBeenCalledWith('emby-del');
  });
});
