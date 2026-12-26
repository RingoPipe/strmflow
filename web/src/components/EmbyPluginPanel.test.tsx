import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { authApi } from '../api/auth';
import { setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { getToasts } from '../stores/toastStore';
import { EmbyPluginPanel } from './EmbyPluginPanel';
import { ConfirmProvider } from './ui/ConfirmDialog';
import type { AppConfig, EmbyServerConfig } from '../types/config';
import type { SyncTask } from '../types/tasks';
import {
  installFetchRouter,
  jsonResponse,
  makeConfig,
  makeOverview,
  makeTask,
} from '../test/fixtures';

function makeEmbyServer(overrides: Partial<EmbyServerConfig> = {}): EmbyServerConfig {
  return {
    id: 'emby-1',
    name: '主 Emby',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: 'https://emby.example.com',
    api_key: '',
    time_delay: 2,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: false,
    path_mappings: [{ from_prefix: '/data/strm', to_prefix: '/mnt/strm' }],
    ...overrides,
  };
}

function renderEmbyPanel(options?: {
  config?: AppConfig;
  tasks?: SyncTask[];
  onSaveConfig?: (next: AppConfig) => Promise<void>;
}) {
  const initialConfig = options?.config ?? makeConfig();
  const tasks = options?.tasks ?? [makeTask()];
  const onSaveConfig = options?.onSaveConfig ?? vi.fn(async () => {});

  setAppDomainsStateForTest({ config: initialConfig, tasks });
  vi.spyOn(authApi, 'saveConfig').mockImplementation(async (next) => {
    await onSaveConfig(next);
    return structuredClone(next);
  });
  vi.spyOn(authApi, 'getOverview').mockResolvedValue(makeOverview());

  const view = render(
    <ConfirmProvider>
      <EmbyPluginPanel />
    </ConfirmProvider>
  );
  return { ...view, onSaveConfig };
}

describe('EmbyPluginPanel', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders empty state, validates required server fields, generates path mapping from task, and saves a server', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderEmbyPanel({
      config: makeConfig({ emby_servers: [] }),
      tasks: [
        makeTask({ id: 'task-1', name: 'Movies Sync', strm_output_dir: '/data/strm/Movies' }),
      ],
    });

    expect(screen.getByText('暂未添加 Emby / Jellyfin 服务器')).toBeInTheDocument();

    // Open Add Server modal
    await user.click(screen.getByRole('button', { name: /添加服务器/ }));
    const dialog = await screen.findByRole('dialog', { name: '添加 Emby 服务器' });

    // Saving without API Key triggers validation error
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请填写名称、内网地址与 API Key' })
    );
    expect(onSaveConfig).not.toHaveBeenCalled();

    // Fill API Key and generate path mapping from task helper
    await user.type(within(dialog).getByPlaceholderText('请输入 Emby API Key'), 'emby-secret-key');
    await user.click(within(dialog).getByRole('button', { name: '生成规则' }));
    expect(within(dialog).getByLabelText('本地 STRM 目录 1')).toHaveValue('/data/strm/Movies');
    expect(within(dialog).getByLabelText('Emby 容器目录 1')).toHaveValue('/mnt/strm');

    // Save server
    await user.click(within(dialog).getByRole('button', { name: '保存' }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Emby 服务器已保存' })
    );
    expect(await screen.findByText('主 Emby')).toBeInTheDocument();
    expect(screen.getByText('主服')).toBeInTheDocument();
  });

  it('tests server connection, jumps to force-refresh from library chip, and guards destructive server deletion', async () => {
    const user = userEvent.setup();
    const calls = installFetchRouter({
      'POST /api/emby/test': () => ({
        server_name: 'Home Emby',
        version: '4.8.10',
        operating_system: 'Linux',
        libraries: [{ item_id: 'lib-1', name: 'Movies', locations: ['/mnt/strm/Movies'] }],
      }),
      'POST /api/emby/force-refresh': () => ({
        results: ['[OK] Home Emby refreshed /mnt/strm/Movies'],
      }),
    });

    const { onSaveConfig } = renderEmbyPanel({
      config: makeConfig({ emby_servers: [makeEmbyServer()] }),
    });

    // Inline test connection
    await user.click(screen.getByRole('button', { name: '测试连接' }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: 'Home Emby v4.8.10 (1 个媒体库)' })
      );
    });

    // Toggle server enabled switch via accessible aria-label, then re-enable before force refresh
    const toggle = screen.getByRole('switch', { name: '启用服务器 主 Emby' });
    expect(toggle).toHaveAttribute('aria-checked', 'true');
    await user.click(toggle);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    expect(toggle).toHaveAttribute('aria-checked', 'false');
    await user.click(toggle);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(2);
    });
    expect(toggle).toHaveAttribute('aria-checked', 'true');

    // Open Edit modal, fetch libraries, and click library location to jump to refresh tab
    await user.click(screen.getByRole('button', { name: '编辑' }));
    const editDialog = await screen.findByRole('dialog', { name: '编辑 Emby 服务器' });
    await user.click(within(editDialog).getByRole('button', { name: '测试连接并获取媒体库' }));

    const libBtn = await within(editDialog).findByRole('button', {
      name: 'Movies: /mnt/strm/Movies',
    });
    await user.click(libBtn);

    // Automatically switched to refresh tab with pre-filled path
    expect(screen.getByRole('tab', { name: '手动指定路径刷新' })).toHaveAttribute(
      'aria-selected',
      'true'
    );
    expect(screen.getByRole('textbox', { name: /目录或文件路径/ })).toHaveValue('/mnt/strm/Movies');

    // Execute force refresh with StrmAssistant subtitle & missing MediaInfo toggles
    await user.click(screen.getByRole('switch', { name: /同步外挂字幕/ }));
    await user.click(screen.getByRole('switch', { name: /顺带提取缺失的媒体信息/ }));
    await user.click(screen.getByRole('button', { name: /立即刷新/ }));
    expect(
      await screen.findByText('[OK] Home Emby refreshed /mnt/strm/Movies')
    ).toBeInTheDocument();
    const forceCall = calls.find((c) => c.url === '/api/emby/force-refresh');
    expect(forceCall?.body).toMatchObject({
      target_path: '/mnt/strm/Movies',
      sync_external_subtitles: true,
      extract_missing_media_info: true,
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已下发刷新指令' })
    );

    // Switch back to servers tab and test destructive deletion cancel + confirm
    await user.click(screen.getByRole('tab', { name: /服务器列表/ }));
    const deleteBtn = screen.getByRole('button', { name: '删除服务器 主 Emby' });

    await user.click(deleteBtn);
    expect(await screen.findByText('删除服务器「主 Emby」？')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(screen.getByText('主 Emby')).toBeInTheDocument();

    await user.click(deleteBtn);
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await waitFor(() => {
      expect(screen.getByText('暂未添加 Emby / Jellyfin 服务器')).toBeInTheDocument();
    });
  });

  it('validates empty path and handles API error in manual force refresh tab', async () => {
    const user = userEvent.setup();
    installFetchRouter({
      'POST /api/emby/force-refresh': () => jsonResponse({ error: 'Emby 连接拒绝' }, 502),
    });

    renderEmbyPanel({
      config: makeConfig({ emby_servers: [makeEmbyServer()] }),
    });

    await user.click(screen.getByRole('tab', { name: '手动指定路径刷新' }));

    // Empty path blocked with validation message
    await user.click(screen.getByRole('button', { name: /立即刷新/ }));
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请填写刷新路径' })
    );

    // Fill path and trigger error response
    await user.type(screen.getByRole('textbox', { name: /目录或文件路径/ }), '/mnt/strm/Anime');
    await user.click(screen.getByRole('button', { name: /立即刷新/ }));
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'Emby 连接拒绝' })
      );
    });
  });

  it('manages Emby webhook secret reset, sync-delete options, and save flow', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderEmbyPanel({
      config: makeConfig({
        server: { ...makeConfig().server, public_url: 'https://strm.example.com' },
      }),
    });

    await user.click(screen.getByRole('tab', { name: 'Webhook 回调与同步删除' }));

    const urlInput = screen.getByLabelText('Emby 回调 URL');
    expect(urlInput).toHaveAttribute('readonly');
    expect(urlInput).toHaveValue(
      'https://strm.example.com/api/webhook/emby?token=<已隐藏，留空保持不变，点击重置生成新密钥>'
    );
    const jellyfinUrlInput = screen.getByLabelText('Jellyfin 回调 URL');
    expect(jellyfinUrlInput).toHaveAttribute('readonly');
    expect(jellyfinUrlInput).toHaveValue(
      'https://strm.example.com/api/webhook/jellyfin?token=<已隐藏，留空保持不变，点击重置生成新密钥>'
    );

    // Reset secret reveals token in URL and enables save
    await user.click(screen.getByRole('button', { name: '重置密钥' }));
    expect((urlInput as HTMLInputElement).value).toMatch(
      /^https:\/\/strm\.example\.com\/api\/webhook\/emby\?token=[0-9a-f]{32}$/
    );
    expect((jellyfinUrlInput as HTMLInputElement).value).toMatch(
      /^https:\/\/strm\.example\.com\/api\/webhook\/jellyfin\?token=[0-9a-f]{32}$/
    );

    // Toggle sync_delete_enabled reveals exclude dirs field
    expect(screen.queryByLabelText('排除保护关键词')).not.toBeInTheDocument();
    const switches = screen.getAllByRole('switch');
    await user.click(switches[1]);
    const excludeInput = screen.getByLabelText('排除保护关键词');
    await user.type(excludeInput, '收藏;纪录片');

    // Save webhook config
    const stickyBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(stickyBar).getByRole('button', { name: /保存配置/ }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const saved = (onSaveConfig as ReturnType<typeof vi.fn>).mock.calls[0][0] as AppConfig;
    expect(saved.emby_webhook.sync_delete_enabled).toBe(true);
    expect(saved.emby_webhook.sync_delete_exclude_dirs).toBe('收藏;纪录片');
    expect(saved.emby_webhook.callback_secret).toMatch(/^[0-9a-f]{32}$/);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Emby Webhook 配置已保存' })
    );
  });

  it('keeps UnsavedChangesBar aligned across all four tabs when MoviePilot or Webhook drafts are dirty', async () => {
    const user = userEvent.setup();
    const { onSaveConfig } = renderEmbyPanel({
      config: makeConfig({ emby_servers: [makeEmbyServer()] }),
    });

    // Edit MoviePilot draft on the moviepilot tab
    await user.click(screen.getByRole('tab', { name: '识别与 MP 联动' }));
    const mpHostInput = screen.getByPlaceholderText('http://127.0.0.1:3000');
    await user.type(mpHostInput, 'http://mp.lan:3000');

    // Verify UnsavedChangesBar stays visible and labeled on all four tabs
    for (const tabName of [
      /服务器列表/,
      '手动指定路径刷新',
      'Webhook 回调与同步删除',
      '识别与 MP 联动',
    ]) {
      await user.click(screen.getByRole('tab', { name: tabName }));
      const bar = screen.getByRole('region', { name: '未保存修改操作栏' });
      expect(within(bar).getByText('MoviePilot 联动配置有未保存的修改')).toBeInTheDocument();
    }

    // Also dirty Webhook draft and switch to servers tab
    await user.click(screen.getByRole('tab', { name: 'Webhook 回调与同步删除' }));
    await user.click(screen.getByRole('button', { name: '重置密钥' }));
    await user.click(screen.getByRole('tab', { name: /服务器列表/ }));

    const combinedBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    expect(
      within(combinedBar).getByText('Webhook 与 MoviePilot 配置有未保存的修改')
    ).toBeInTheDocument();

    // Save both dirty drafts directly from the servers tab
    await user.click(within(combinedBar).getByRole('button', { name: /保存配置/ }));
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
    const saved = (onSaveConfig as ReturnType<typeof vi.fn>).mock.calls[0][0] as AppConfig;
    expect(saved.moviepilot?.host).toBe('http://mp.lan:3000');
    expect(saved.emby_webhook.callback_secret).toMatch(/^[0-9a-f]{32}$/);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: 'Webhook 与 MoviePilot 配置已保存' })
    );
    expect(screen.queryByRole('region', { name: '未保存修改操作栏' })).not.toBeInTheDocument();

    // Dirty MoviePilot again, switch to refresh tab, and discard
    await user.click(screen.getByRole('tab', { name: '识别与 MP 联动' }));
    await user.type(screen.getByPlaceholderText('http://127.0.0.1:3000'), '/extra');
    await user.click(screen.getByRole('tab', { name: '手动指定路径刷新' }));
    const discardBar = screen.getByRole('region', { name: '未保存修改操作栏' });
    await user.click(within(discardBar).getByRole('button', { name: '放弃修改' }));
    expect(screen.queryByRole('region', { name: '未保存修改操作栏' })).not.toBeInTheDocument();
  });

  it('opens the audit tab directly when presetAuditTaskId is provided', () => {
    const onClearPresetAuditTaskId = vi.fn();
    setAppDomainsStateForTest({
      config: makeConfig({ emby_servers: [makeEmbyServer()] }),
      tasks: [makeTask({ id: 'task-audit-1', name: '审计任务', strm_output_dir: '/data/strm/A' })],
    });

    render(
      <ConfirmProvider>
        <EmbyPluginPanel
          presetAuditTaskId="task-audit-1"
          onClearPresetAuditTaskId={onClearPresetAuditTaskId}
        />
      </ConfirmProvider>
    );

    expect(screen.getByRole('tab', { name: '媒体库体检' })).toHaveAttribute(
      'aria-selected',
      'true'
    );
    expect(screen.getByText('媒体库与本地 STRM 一致性体检')).toBeInTheDocument();
    expect(onClearPresetAuditTaskId).toHaveBeenCalledTimes(1);
  });

  it('returns null when config is not loaded and wires MoviePilot tab actions and header save button', async () => {
    const user = userEvent.setup();
    setAppDomainsStateForTest({ config: null, tasks: [] });
    const { container, unmount } = render(
      <ConfirmProvider>
        <EmbyPluginPanel />
      </ConfirmProvider>
    );
    expect(container).toBeEmptyDOMElement();
    unmount();

    const calls = installFetchRouter({
      'POST /api/moviepilot/test': () => ({
        connected: true,
        message: 'MP 连接成功',
      }),
      'POST /api/moviepilot/sync-templates': () => ({
        connected: true,
        message: '模板已同步',
        movie_rename_format: '{{title}} ({{year}})',
        tv_rename_format: '{{title}} {{season_episode}}',
      }),
      'POST /api/moviepilot/test-parse': () => ({
        matched_by: 'tv_template',
        title: '药屋少女的呢喃',
        year: '2025',
        season_episode: 'S01E59',
        quality: '1080p',
        media_specs: '简日双语',
        specs: { release_group: '喵萌奶茶屋', language: '简日双语' },
      }),
    });

    const { onSaveConfig } = renderEmbyPanel({
      config: makeConfig({ emby_servers: [makeEmbyServer()] }),
    });

    await user.click(screen.getByRole('tab', { name: '识别与 MP 联动' }));
    await user.type(screen.getByPlaceholderText('http://127.0.0.1:3000'), 'http://mp.lan:3000');

    await user.click(screen.getByRole('button', { name: '测试连接' }));
    await waitFor(() => {
      expect(calls.some((c) => c.url === '/api/moviepilot/test')).toBe(true);
    });

    await user.click(screen.getByRole('button', { name: '一键同步模板' }));
    await waitFor(() => {
      expect(calls.some((c) => c.url === '/api/moviepilot/sync-templates')).toBe(true);
    });

    await user.click(screen.getByRole('button', { name: '测试解析' }));
    expect(await screen.findByText('剧集模板反解')).toBeInTheDocument();

    // Save via PageHeader primary save button
    const saveButtons = screen.getAllByRole('button', { name: /保存配置/ });
    await user.click(saveButtons[0]);
    await waitFor(() => {
      expect(onSaveConfig).toHaveBeenCalledTimes(1);
    });
  });
});
