import type { ReactNode } from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { integrationsApi } from '../../api/integrations';
import type {
  AppConfig,
  EmbyServerConfig,
  EmbyTestResult,
  MoviePilotTestResult,
  MpTemplateParseResult,
} from '../../types/config';
import { installFetchRouter, jsonResponse, makeConfig } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useEmbyPluginState } from './useEmbyPluginState';
import { getToasts, resetToastStore } from '../../stores/toastStore';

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
  afterEach(() => {
    vi.restoreAllMocks();
  });
  it('handles adding, validating, editing, toggling, and saving Emby servers', async () => {
    const config = makeConfig({ emby_servers: [] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请填写名称、内网地址与 API Key' })
    );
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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Emby 服务器已保存' })
    );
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

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Home Emby v4.8.10 (1 个媒体库)' })
    );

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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '连接成功: Home Emby v4.8.10' })
    );

    // API error notifies error
    shouldFail = true;
    await act(async () => {
      await result.current.testServerInline(server);
      await result.current.testEditingServer();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '连接超时' })
    );
  });

  it('guards server deletion with confirmDialog and supports jumpToForceRefresh + runForceRefresh', async () => {
    const user = userEvent.setup();
    const server = makeServer();
    const config = makeConfig({ emby_servers: [server] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    installFetchRouter({
      'POST /api/emby/force-refresh/inspect': () => ({
        resolved_path: '/mnt/strm/Movies',
        matched_task: {
          task_id: 't1',
          task_name: 'Movies',
          drive_id: 'drv-1',
          drive_name: 'gd',
          cloud_dir_path: '/gd/Movies',
          local_dir_path: '/mnt/strm/Movies',
          conflict_policy: 'KeepLocal',
          download_missing_meta: true,
        },
        cloud_meta_count: 3,
        missing_local_count: 1,
        diff_local_count: 1,
        synced_identical_count: 1,
        oversized_count: 0,
        sample_missing_names: ['banner.jpg'],
        sample_diff_names: ['poster.jpg'],
        can_pull_cloud_meta: true,
      }),
      'POST /api/emby/force-refresh': () => ({
        results: ['[OK] refreshed /mnt/strm/Movies'],
        meta_downloaded: 1,
      }),
    });

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请填写刷新路径' })
    );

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

    // Run force refresh (defaults to scan_files mode)
    const forceSpy = vi.spyOn(integrationsApi, 'embyForceRefresh');
    await act(async () => {
      await result.current.runForceRefresh();
    });
    expect(forceSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        server_id: 'emby-1',
        target_path: '/mnt/strm/Movies',
        refresh_mode: 'scan_files',
        replace_all_metadata: false,
        replace_all_images: false,
      }),
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
    expect(result.current.forcing).toBe(false);
    expect(result.current.forceLogs).toEqual(['[OK] refreshed /mnt/strm/Movies']);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已下发刷新指令' })
    );

    // Switching to subtitles_only auto-enables syncExternalSubtitles and validates if manually cleared
    act(() => {
      result.current.setRefreshMode('subtitles_only');
    });
    expect(result.current.syncExternalSubtitles).toBe(true);

    resetToastStore();
    act(() => {
      result.current.setSyncExternalSubtitles(false);
    });
    await act(async () => {
      await result.current.runForceRefresh();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: '仅神医同步模式请至少开启一项神医同步开关',
      })
    );

    // Switching to refresh_metadata passes replace flags and cloud_meta_sync verbatim
    forceSpy.mockClear();
    act(() => {
      result.current.setCloudMetaSync('missing_only');
      result.current.setRefreshMode('refresh_metadata');
      result.current.setReplaceAllMeta(true);
      result.current.setReplaceAllImages(true);
    });
    await act(async () => {
      await result.current.runForceRefresh();
    });
    expect(forceSpy).toHaveBeenCalledWith(
      expect.objectContaining({
        refresh_mode: 'refresh_metadata',
        cloud_meta_sync: 'missing_only',
        replace_all_metadata: true,
        replace_all_images: true,
      }),
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
  });

  it('rotates webhook secret, tracks dirty state, resets draft, and handles save success/error', async () => {
    const config = makeConfig({
      server: { ...makeConfig().server, public_url: 'https://strm.example.com' },
    });
    let failSave = false;
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {
      if (failSave) throw new Error('保存失败');
    });

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '保存失败' })
    );
    expect(result.current.savingWebhook).toBe(false);

    // Save success
    failSave = false;
    await act(async () => {
      await result.current.saveWebhookConfig();
    });
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: 'Emby Webhook 配置已保存' })
      );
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

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
      wrapper,
    });

    await act(async () => {
      await result.current.toggleServerEnabled(0, server, false);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '切换 Emby 失败' })
    );

    let deletePromise: Promise<void> | undefined;
    act(() => {
      deletePromise = result.current.deleteServer(0, server);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise;
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '删除 Emby 失败' })
    );
  });

  it('preserves concurrent user edits during syncMpTemplates via functional state merge', async () => {
    let resolveSync!: (res: MoviePilotTestResult) => void;
    let syncSignal: AbortSignal | undefined;
    vi.spyOn(integrationsApi, 'syncMoviePilotTemplates').mockImplementation((_cfg, opts) => {
      syncSignal = opts?.signal;
      return new Promise<MoviePilotTestResult>((resolve) => {
        resolveSync = resolve;
      });
    });

    const config = makeConfig();
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
      wrapper,
    });

    act(() => {
      result.current.setMpCfg((prev) => ({
        ...prev,
        host: 'http://mp.local:3000',
        tv_rename_format: 'initial-tv-format',
      }));
    });

    let syncPromise!: Promise<void>;
    act(() => {
      syncPromise = result.current.syncMpTemplates();
    });
    expect(result.current.syncingMp).toBe(true);
    expect(syncSignal?.aborted).toBe(false);

    // Edit unrelated fields and TV template while sync request is in flight
    act(() => {
      result.current.setMpCfg((prev) => ({
        ...prev,
        host: 'http://mp.updated:3001',
        api_key: 'live-edited-key',
        tv_rename_format: 'user-edited-tv-format',
      }));
    });

    await act(async () => {
      resolveSync({
        connected: true,
        message: '模板同步成功',
        movie_rename_format: '{{title}} ({{year}})',
        tv_rename_format: '',
      });
      await syncPromise;
    });

    expect(result.current.syncingMp).toBe(false);
    expect(result.current.mpCfg.host).toBe('http://mp.updated:3001');
    expect(result.current.mpCfg.api_key).toBe('live-edited-key');
    expect(result.current.mpCfg.movie_rename_format).toBe('{{title}} ({{year}})');
    expect(result.current.mpCfg.tv_rename_format).toBe('user-edited-tv-format');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '模板同步成功（请点击保存使其生效）' })
    );
  });

  it('aborts stale inline and modal Emby server tests and prevents stale state updates', async () => {
    const serverA = makeServer({ id: 'emby-a', name: 'Server A' });
    const serverB = makeServer({ id: 'emby-b', name: 'Server B' });
    const config = makeConfig({ emby_servers: [serverA, serverB] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    const resolvers: Array<(res: EmbyTestResult) => void> = [];
    const signals: Array<AbortSignal | undefined> = [];
    vi.spyOn(integrationsApi, 'testEmbyServer').mockImplementation((_srv, opts) => {
      signals.push(opts?.signal);
      return new Promise<EmbyTestResult>((resolve) => {
        resolvers.push(resolve);
      });
    });

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
      wrapper,
    });

    // Trigger inline test for server A then immediately server B
    let inlineA!: Promise<void>;
    let inlineB!: Promise<void>;
    act(() => {
      inlineA = result.current.testServerInline(serverA);
    });
    expect(result.current.testingServerId).toBe('emby-a');
    expect(signals[0]?.aborted).toBe(false);

    act(() => {
      inlineB = result.current.testServerInline(serverB);
    });
    expect(result.current.testingServerId).toBe('emby-b');
    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);

    // Late resolution for server A is ignored and does not clear server B busy state
    await act(async () => {
      resolvers[0]({
        server_name: 'Stale A',
        version: '4.7.0',
        operating_system: 'Linux',
        libraries: [],
      });
      await inlineA;
    });
    expect(result.current.testingServerId).toBe('emby-b');
    expect(getToasts()).toHaveLength(0);

    await act(async () => {
      resolvers[1]({
        server_name: 'Fresh B',
        version: '4.8.10',
        operating_system: 'Linux',
        libraries: [{ item_id: 'lib-1', name: 'TV', locations: ['/mnt/tv'] }],
      });
      await inlineB;
    });
    expect(result.current.testingServerId).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Fresh B v4.8.10 (1 个媒体库)' })
    );

    // Modal test canceled when switching to another server modal
    act(() => {
      result.current.openEditServer(0, serverA);
    });
    let modalTestA!: Promise<void>;
    act(() => {
      modalTestA = result.current.testEditingServer();
    });
    expect(result.current.testingEditingServer).toBe(true);
    expect(signals[2]?.aborted).toBe(false);

    act(() => {
      result.current.openEditServer(1, serverB);
    });
    expect(signals[2]?.aborted).toBe(true);
    expect(result.current.testingEditingServer).toBe(false);

    await act(async () => {
      resolvers[2]({
        server_name: 'Stale Modal A',
        version: '4.7.0',
        operating_system: 'Linux',
        libraries: [],
      });
      await modalTestA;
    });
    expect(result.current.testInfo).toBeNull();
    expect(getToasts()).toHaveLength(1);
  });

  it('saves and discards combined dirty webhook and MoviePilot drafts together', async () => {
    const config = makeConfig();
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
      wrapper,
    });

    act(() => {
      result.current.resetWebhookSecret();
      result.current.setMpCfg((prev) => ({ ...prev, host: 'http://mp.internal:3000' }));
    });

    expect(result.current.hasUnsavedChanges).toBe(true);
    expect(result.current.unsavedChangesMessage).toBe('Webhook 与 MoviePilot 配置有未保存的修改');

    await act(async () => {
      await result.current.saveAllDirtyConfigs();
    });

    expect(onSaveConfig).toHaveBeenCalledTimes(1);
    expect(onSaveConfig.mock.calls[0][0].moviepilot?.host).toBe('http://mp.internal:3000');
    expect(onSaveConfig.mock.calls[0][0].emby_webhook.callback_secret).toMatch(/^[0-9a-f]{32}$/);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Webhook 与 MoviePilot 配置已保存' })
    );

    // Dirty both again and discard both at once
    act(() => {
      result.current.resetWebhookSecret();
      result.current.setMpCfg((prev) => ({ ...prev, host: 'http://mp.temp:3000' }));
    });
    expect(result.current.hasUnsavedChanges).toBe(true);

    act(() => {
      result.current.discardAllDirtyConfigs();
    });
    expect(result.current.hasUnsavedChanges).toBe(false);
    expect(result.current.isWebhookDirty).toBe(false);
    expect(result.current.isMpDirty).toBe(false);
  });

  it('resets forceServerId when the selected server is deleted or removed from config', async () => {
    const user = userEvent.setup();
    const serverA = makeServer({ id: 'emby-a', name: 'Emby A' });
    const serverB = makeServer({ id: 'emby-b', name: 'Emby B' });
    let currentConfig = makeConfig({ emby_servers: [serverA, serverB] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    const { result, rerender } = renderHook(
      ({ cfg }) => useEmbyPluginState({ config: cfg, onSaveConfig }),
      {
        initialProps: { cfg: currentConfig },
        wrapper,
      }
    );

    act(() => {
      result.current.setForceServerId('emby-a');
    });
    expect(result.current.forceServerId).toBe('emby-a');

    // Deleting the selected server resets forceServerId immediately even before config prop updates
    let deletePromise: Promise<void> | undefined;
    act(() => {
      deletePromise = result.current.deleteServer(0, serverA);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await act(async () => {
      await deletePromise;
    });
    expect(result.current.forceServerId).toBe('');

    // Selecting serverB then removing it from config prop also resets forceServerId
    act(() => {
      result.current.setForceServerId('emby-b');
    });
    expect(result.current.forceServerId).toBe('emby-b');

    currentConfig = makeConfig({ emby_servers: [serverA] });
    rerender({ cfg: currentConfig });
    expect(result.current.forceServerId).toBe('');
  });

  it('preserves a newer forceServerId selection if switched while deleteServer is in flight', async () => {
    const user = userEvent.setup();
    const serverA = makeServer({ id: 'emby-a', name: 'Emby A' });
    const serverB = makeServer({ id: 'emby-b', name: 'Emby B' });
    const config = makeConfig({ emby_servers: [serverA, serverB] });
    let resolveSave!: () => void;
    const onSaveConfig = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveSave = resolve;
        })
    );

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
      wrapper,
    });

    act(() => {
      result.current.setForceServerId('emby-a');
    });
    expect(result.current.forceServerId).toBe('emby-a');

    let deletePromise: Promise<void> | undefined;
    act(() => {
      deletePromise = result.current.deleteServer(0, serverA);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });

    // Switch target server while deleteServer save is still in flight
    act(() => {
      result.current.setForceServerId('emby-b');
    });
    expect(result.current.forceServerId).toBe('emby-b');

    await act(async () => {
      resolveSave();
      await deletePromise;
    });
    expect(result.current.forceServerId).toBe('emby-b');
  });

  it('rejects unsaved server IDs in jumpToForceRefresh, blocks disabled servers, and notifies error on partial_failure', async () => {
    const enabledSrv = makeServer({ id: 'emby-ok', name: 'Emby OK', enabled: true });
    const disabledSrv = makeServer({ id: 'emby-off', name: 'Emby Off', enabled: false });
    const config = makeConfig({ emby_servers: [enabledSrv, disabledSrv] });
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    installFetchRouter({
      'POST /api/emby/force-refresh/inspect': () => ({
        resolved_path: '/mnt/strm/Movies',
        matched_task: null,
        cloud_meta_count: 0,
        missing_local_count: 0,
        diff_local_count: 0,
        synced_identical_count: 0,
        oversized_count: 0,
        sample_missing_names: [],
        sample_diff_names: [],
        can_pull_cloud_meta: false,
        reason: '未匹配到关联的网盘同步任务（仅可执行 Emby 刷新）',
      }),
      'POST /api/emby/force-refresh': () => ({
        results: [
          'Emby [Emby OK] 深度刷新成功 ItemId=[ep-1]',
          'Emby [Emby Bad] 刷新失败: connection refused',
        ],
        failed_count: 1,
        partial_failure: true,
      }),
    });

    const { result } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
      wrapper,
    });

    // Unsaved server modal stays open and forceServerId is not assigned
    act(() => {
      result.current.openAddServer();
    });
    const unsavedId = result.current.editSrv!.item.id;
    act(() => {
      result.current.jumpToForceRefresh(unsavedId, '/mnt/strm/Movies');
    });
    expect(result.current.editSrv).not.toBeNull();
    expect(result.current.tab).toBe('servers');
    expect(result.current.forceServerId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请先保存该 Emby 服务器后再跳转强制刷新' })
    );

    // Disabled server cannot be submitted
    resetToastStore();
    act(() => {
      result.current.setForceServerId('emby-off');
      result.current.setForcePath('/mnt/strm/Movies');
    });
    await act(async () => {
      await result.current.runForceRefresh();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: '服务器「Emby Off」已禁用，请先启用或切换目标服务器',
      })
    );
    expect(result.current.forceLogs).toEqual([]);

    // Partial failure keeps forceLogs and shows error toast
    resetToastStore();
    act(() => {
      result.current.setForceServerId('');
    });
    await act(async () => {
      await result.current.runForceRefresh();
    });
    expect(result.current.forceLogs).toEqual([
      'Emby [Emby OK] 深度刷新成功 ItemId=[ep-1]',
      'Emby [Emby Bad] 刷新失败: connection refused',
    ]);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'error',
        text: '部分服务器刷新失败（1 台失败），请查看下方日志',
      })
    );
  });

  it('aborts stale and post-unmount testMpConnection and testMpParse requests', async () => {
    const config = makeConfig();
    const onSaveConfig = vi.fn(async (_next: AppConfig) => {});

    const connSignals: Array<AbortSignal | undefined> = [];
    const connResolvers: Array<(res: MoviePilotTestResult) => void> = [];
    const connRejectors: Array<(err: unknown) => void> = [];
    vi.spyOn(integrationsApi, 'testMoviePilot').mockImplementation((_cfg, opts) => {
      connSignals.push(opts?.signal);
      return new Promise<MoviePilotTestResult>((resolve, reject) => {
        connResolvers.push(resolve);
        connRejectors.push(reject);
      });
    });

    const parseSignals: Array<AbortSignal | undefined> = [];
    const parseResolvers: Array<(res: MpTemplateParseResult) => void> = [];
    vi.spyOn(integrationsApi, 'testMoviePilotParse').mockImplementation((_payload, opts) => {
      parseSignals.push(opts?.signal);
      return new Promise<MpTemplateParseResult>((resolve) => {
        parseResolvers.push(resolve);
      });
    });

    const makeParseResult = (title: string): MpTemplateParseResult => ({
      matched_by: 'tv_template',
      title,
      year: '2025',
      season_episode: 'S01E01',
      quality: '1080p',
      media_specs: '1080p',
      specs: {
        resolution: '1080p',
        source: '',
        video_codec: '',
        hdr_range: '',
        bit_depth: '',
        audio_codec: '',
        release_group: 'VCB-Studio',
        language: '简繁内封',
      },
    });

    const { result, unmount } = renderHook(() => useEmbyPluginState({ config, onSaveConfig }), {
      wrapper,
    });

    // Overlapping testMpConnection aborts the first call and suppresses its late error.
    let conn1!: Promise<void>;
    let conn2!: Promise<void>;
    act(() => {
      conn1 = result.current.testMpConnection();
    });
    expect(result.current.testingMp).toBe(true);
    expect(connSignals[0]?.aborted).toBe(false);

    act(() => {
      conn2 = result.current.testMpConnection();
    });
    expect(connSignals[0]?.aborted).toBe(true);
    expect(connSignals[1]?.aborted).toBe(false);

    await act(async () => {
      connRejectors[0](new DOMException('Aborted', 'AbortError'));
      await conn1;
    });
    expect(result.current.testingMp).toBe(true);
    expect(getToasts()).toEqual([]);

    await act(async () => {
      connResolvers[1]({
        connected: true,
        message: 'MoviePilot 连接成功',
        movie_rename_format: '',
        tv_rename_format: '',
      });
      await conn2;
    });
    expect(result.current.testingMp).toBe(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'MoviePilot 连接成功' })
    );

    // Overlapping testMpParse aborts the first call and ignores its stale parseResult.
    let parse1!: Promise<void>;
    let parse2!: Promise<void>;
    act(() => {
      parse1 = result.current.testMpParse('Old Sample S01E01.mkv', 'episode');
    });
    expect(result.current.testingParse).toBe(true);
    expect(parseSignals[0]?.aborted).toBe(false);

    act(() => {
      parse2 = result.current.testMpParse('New Sample S01E02.mkv', 'episode');
    });
    expect(parseSignals[0]?.aborted).toBe(true);
    expect(parseSignals[1]?.aborted).toBe(false);

    await act(async () => {
      parseResolvers[0](makeParseResult('Stale Show'));
      await parse1;
    });
    expect(result.current.parseResult).toBeNull();
    expect(result.current.testingParse).toBe(true);

    await act(async () => {
      parseResolvers[1](makeParseResult('Fresh Show'));
      await parse2;
    });
    expect(result.current.testingParse).toBe(false);
    expect(result.current.parseResult?.title).toBe('Fresh Show');

    // Unmounting aborts in-flight connection and parse requests without post-unmount toasts.
    resetToastStore();
    let conn3!: Promise<void>;
    let parse3!: Promise<void>;
    act(() => {
      conn3 = result.current.testMpConnection();
      parse3 = result.current.testMpParse('After Unmount S01E03.mkv', 'episode');
    });
    expect(connSignals[2]?.aborted).toBe(false);
    expect(parseSignals[2]?.aborted).toBe(false);

    unmount();
    expect(connSignals[2]?.aborted).toBe(true);
    expect(parseSignals[2]?.aborted).toBe(true);

    await act(async () => {
      connResolvers[2]({
        connected: true,
        message: 'Stale after unmount',
        movie_rename_format: '',
        tv_rename_format: '',
      });
      parseResolvers[2](makeParseResult('Stale after unmount'));
      await Promise.all([conn3, parse3]);
    });
    expect(getToasts()).toEqual([]);
  });
});
