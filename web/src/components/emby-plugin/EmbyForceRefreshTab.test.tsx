import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../api/filemanager';
import { integrationsApi } from '../../api/integrations';
import type { EmbyServerConfig } from '../../types/config';
import {
  EmbyForceRefreshTab,
  type EmbyForceRefreshActions,
  type EmbyForceRefreshForm,
} from './EmbyForceRefreshTab';

function makeServer(overrides: Partial<EmbyServerConfig> = {}): EmbyServerConfig {
  return {
    id: 'emby-1',
    name: '主 Emby',
    enabled: true,
    host: 'http://127.0.0.1:8096',
    public_host: '',
    api_key: '',
    time_delay: 1,
    refresh_on_strm: true,
    refresh_on_metadata: true,
    refresh_on_wash: true,
    path_mappings: [],
    ...overrides,
  };
}

type FlatTabOverrides = Partial<
  EmbyForceRefreshForm &
    EmbyForceRefreshActions & {
      servers: EmbyServerConfig[];
      forcing: boolean;
      forceLogs: string[];
    }
>;

function buildTabProps(overrides: FlatTabOverrides = {}) {
  const actions: EmbyForceRefreshActions = {
    onChangeServerId: overrides.onChangeServerId ?? vi.fn(),
    onChangePath: overrides.onChangePath ?? vi.fn(),
    onChangeRefreshMode: overrides.onChangeRefreshMode ?? vi.fn(),
    onChangeCloudMetaSync: overrides.onChangeCloudMetaSync ?? vi.fn(),
    onChangeReplaceAllMeta: overrides.onChangeReplaceAllMeta ?? vi.fn(),
    onChangeReplaceAllImages: overrides.onChangeReplaceAllImages ?? vi.fn(),
    onChangeSyncExternalSubtitles: overrides.onChangeSyncExternalSubtitles ?? vi.fn(),
    onChangeExtractMissingMediaInfo: overrides.onChangeExtractMissingMediaInfo ?? vi.fn(),
    onForceRefresh: overrides.onForceRefresh ?? vi.fn(async () => {}),
  };
  const form: EmbyForceRefreshForm = {
    forceServerId: overrides.forceServerId ?? '',
    forcePath: overrides.forcePath ?? '',
    forcePathError: overrides.forcePathError,
    refreshMode: overrides.refreshMode ?? 'scan_files',
    cloudMetaSync: overrides.cloudMetaSync ?? 'none',
    inspectResult: overrides.inspectResult ?? null,
    inspectLoading: overrides.inspectLoading ?? false,
    inspectError: overrides.inspectError ?? '',
    replaceAllMeta: overrides.replaceAllMeta ?? false,
    replaceAllImages: overrides.replaceAllImages ?? false,
    syncExternalSubtitles: overrides.syncExternalSubtitles ?? false,
    extractMissingMediaInfo: overrides.extractMissingMediaInfo ?? false,
  };
  return {
    servers: overrides.servers ?? [makeServer()],
    form,
    forcing: overrides.forcing ?? false,
    forceLogs: overrides.forceLogs ?? [],
    actions,
  };
}

function renderTab(overrides: FlatTabOverrides = {}) {
  const props = buildTabProps(overrides);
  const view = render(<EmbyForceRefreshTab {...props} />);
  return {
    ...view,
    ...props.actions,
    rerenderWith: (next: FlatTabOverrides) =>
      view.rerender(<EmbyForceRefreshTab {...buildTabProps(next)} />),
  };
}

describe('EmbyForceRefreshTab', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('wires target server select, path input, refresh mode switcher, metadata options, and submit button with zero axe violations', async () => {
    const user = userEvent.setup();
    const {
      container,
      rerenderWith,
      onChangeServerId,
      onChangePath,
      onChangeRefreshMode,
      onChangeReplaceAllMeta,
      onChangeReplaceAllImages,
      onForceRefresh,
    } = renderTab();

    const serverSelect = screen.getByLabelText('目标服务器');
    expect(screen.getByRole('option', { name: '全部已启用服务器' })).toBeInTheDocument();
    expect(
      screen.getByRole('option', { name: '主 Emby (http://127.0.0.1:8096)' })
    ).toBeInTheDocument();
    await user.selectOptions(serverSelect, 'emby-1');
    expect(onChangeServerId).toHaveBeenCalledWith('emby-1');

    await user.type(screen.getByRole('textbox', { name: /目录或文件路径/ }), '/mnt/strm/Anime');
    expect(onChangePath).toHaveBeenCalled();

    // Default scan_files mode hides FullRefresh metadata options
    const scanBtn = screen.getByRole('button', { name: '扫描媒体库文件' });
    const metaBtn = screen.getByRole('button', { name: '刷新元数据' });
    const subOnlyBtn = screen.getByRole('button', { name: '仅神医同步' });
    expect(scanBtn).toHaveAttribute('aria-pressed', 'true');
    expect(screen.queryByLabelText('元数据刷新模式')).not.toBeInTheDocument();

    await user.click(metaBtn);
    expect(onChangeRefreshMode).toHaveBeenCalledWith('refresh_metadata');
    await user.click(subOnlyBtn);
    expect(onChangeRefreshMode).toHaveBeenCalledWith('subtitles_only');

    // Switching to refresh_metadata exposes native Emby metadata mode & image replace switch
    rerenderWith({
      refreshMode: 'refresh_metadata',
      replaceAllMeta: false,
      replaceAllImages: false,
      onChangeReplaceAllMeta,
      onChangeReplaceAllImages,
      onForceRefresh,
    });

    const metaModeSelect = screen.getByLabelText('元数据刷新模式');
    expect(metaModeSelect).toHaveValue('search_missing');
    await user.selectOptions(metaModeSelect, 'replace_all');
    expect(onChangeReplaceAllMeta).toHaveBeenCalledWith(true);

    const imgSwitch = screen.getByRole('switch', { name: /替换现有图像/ });
    const subSwitch = screen.getByRole('switch', { name: /同步外挂字幕/ });
    const extractSwitch = screen.getByRole('switch', { name: /顺带提取缺失的媒体信息/ });
    expect(imgSwitch).toHaveAttribute('aria-checked', 'false');
    expect(subSwitch).toHaveAttribute('aria-checked', 'false');
    expect(extractSwitch).toHaveAttribute('aria-checked', 'false');

    await user.click(imgSwitch);
    expect(onChangeReplaceAllImages).toHaveBeenCalledWith(true);

    const refreshBtn = screen.getByRole('button', { name: /立即刷新/ });
    expect(refreshBtn).toBeEnabled();
    await user.click(refreshBtn);
    expect(onForceRefresh).toHaveBeenCalledTimes(1);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('disables submit button while forcing and renders force refresh log output', () => {
    renderTab({
      forcing: true,
      forceLogs: ['[OK] 主 Emby refreshed /mnt/strm/Anime', '[SKIP] Emby 从节点 disabled'],
    });

    expect(screen.getByRole('button', { name: /立即刷新/ })).toBeDisabled();
    expect(screen.getByText('[OK] 主 Emby refreshed /mnt/strm/Anime')).toBeInTheDocument();
    expect(screen.getByText('[SKIP] Emby 从节点 disabled')).toBeInTheDocument();
  });

  it('marks disabled servers in select, blocks submitting a disabled server, and highlights partial-failure logs', () => {
    renderTab({
      servers: [
        makeServer({ id: 'emby-1', name: '主 Emby', enabled: true }),
        makeServer({
          id: 'emby-2',
          name: '备用 Emby',
          host: 'http://127.0.0.1:8097',
          enabled: false,
        }),
      ],
      forceServerId: 'emby-2',
      forceLogs: [
        'Emby [主 Emby] 深度刷新成功 ItemId=[ep-1]',
        'Emby [备用 Emby] 刷新失败: connection refused',
      ],
    });

    const disabledOpt = screen.getByRole('option', {
      name: '备用 Emby (http://127.0.0.1:8097)（已禁用）',
    });
    expect(disabledOpt).toBeDisabled();
    expect(screen.getByText('该服务器已禁用，请先启用或选择其他目标服务器')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /立即刷新/ })).toBeDisabled();

    const okLine = screen.getByText('Emby [主 Emby] 深度刷新成功 ItemId=[ep-1]');
    const failLine = screen.getByText('Emby [备用 Emby] 刷新失败: connection refused');
    expect(okLine).toHaveClass('text-emerald-700');
    expect(failLine).toHaveClass('text-red-700');
  });

  it('pre-mounts a role=log polite live region with aria-atomic=false and appends logs without moving focus', async () => {
    const { container, rerenderWith } = renderTab({ forceLogs: [] });

    const logRegion = screen.getByRole('log');
    expect(logRegion).toHaveAttribute('aria-live', 'polite');
    expect(logRegion).toHaveAttribute('aria-atomic', 'false');
    expect(logRegion).toHaveTextContent('');

    const refreshBtn = screen.getByRole('button', { name: /立即刷新/ });
    refreshBtn.focus();

    rerenderWith({
      forcePath: '/mnt/strm/Anime',
      forceLogs: ['[OK] 主 Emby refreshed /mnt/strm/Anime'],
    });

    expect(screen.getByRole('log')).toBe(logRegion);
    expect(logRegion).toHaveTextContent('[OK] 主 Emby refreshed /mnt/strm/Anime');
    expect(document.activeElement).toBe(refreshBtn);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders cloud metadata inspect banner, pre-pull selector, and overwrite conflict warning', async () => {
    const user = userEvent.setup();
    const onChangeCloudMetaSync = vi.fn();
    const { rerenderWith } = renderTab({
      forcePath: '/E/Anime/ShowA',
      inspectLoading: true,
    });
    expect(screen.getByText('正在探测网盘与本地元数据状态...')).toBeInTheDocument();

    rerenderWith({
      forcePath: '/E/Anime/ShowA',
      inspectError: '索引不可用',
    });
    expect(screen.getByText('元数据状态探测失败：索引不可用')).toBeInTheDocument();

    rerenderWith({
      forcePath: '/E/Anime/ShowA',
      cloudMetaSync: 'missing_only',
      refreshMode: 'refresh_metadata',
      replaceAllImages: true,
      onChangeCloudMetaSync,
      inspectResult: {
        resolved_path: '/E/Anime/ShowA',
        matched_task: {
          task_id: 't1',
          task_name: 'Anime',
          drive_id: 'drv1',
          drive_name: 'gdshare',
          cloud_dir_path: '/gdshare/Anime/ShowA',
          local_dir_path: '/E/Anime/ShowA',
          conflict_policy: 'NewerWins',
          download_missing_meta: true,
        },
        cloud_meta_count: 6,
        missing_local_count: 2,
        diff_local_count: 1,
        synced_identical_count: 2,
        oversized_count: 1,
        sample_missing_names: ['banner.jpg', 'clearart.png'],
        sample_diff_names: ['poster.jpg'],
        can_pull_cloud_meta: true,
      },
    });

    expect(screen.getByText(/关联任务「Anime」/)).toBeInTheDocument();
    expect(screen.getByText(/缺失样例：banner.jpg、clearart.png/)).toBeInTheDocument();
    expect(screen.getByText(/差异样例：poster.jpg/)).toBeInTheDocument();
    expect(screen.getByText(/可能会再次覆盖刚拉取的本地文件/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /拉取并覆盖/ }));
    expect(onChangeCloudMetaSync).toHaveBeenCalledWith('overwrite');
  });

  it('shows unavailable pull reason when can_pull_cloud_meta is false and reflects replace_all mode', () => {
    renderTab({
      forcePath: '/E/Unmapped',
      refreshMode: 'refresh_metadata',
      replaceAllMeta: true,
      cloudMetaSync: 'overwrite',
      inspectResult: {
        resolved_path: '/E/Unmapped',
        matched_task: undefined,
        cloud_meta_count: 0,
        missing_local_count: 0,
        diff_local_count: 0,
        synced_identical_count: 0,
        oversized_count: 0,
        sample_missing_names: [],
        sample_diff_names: [],
        can_pull_cloud_meta: false,
        reason: '未匹配到同步任务，无法预拉取网盘元数据',
      },
    });

    expect(
      screen.getAllByText('未匹配到同步任务，无法预拉取网盘元数据').length
    ).toBeGreaterThanOrEqual(2);
    expect(screen.getByRole('button', { name: '不拉取' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByLabelText('元数据刷新模式')).toHaveValue('replace_all');
  });

  it('opens the refresh path picker modal, selects a directory, and closes the modal', async () => {
    const user = userEvent.setup();
    vi.spyOn(fileManagerApi, 'fmListMedia').mockResolvedValue([
      {
        id: 'local',
        medium: 'local',
        group: 'local',
        label: '本地 STRM',
        drive_id: '',
        root_path: '/data/strm',
        subtitle: '/data/strm',
        read_only: false,
        removable: false,
      },
    ]);
    vi.spyOn(fileManagerApi, 'fmList').mockResolvedValue({
      medium: 'local',
      drive_id: '',
      current_id: '',
      current_path: '/data/strm/Anime',
      source: 'local',
      read_only: false,
      breadcrumbs: [{ id: '', name: 'strm', path: '/data/strm' }],
      entries: [],
    });
    vi.spyOn(integrationsApi, 'inspectEmbyForceRefresh').mockResolvedValue({
      resolved_path: '/data/strm/Anime',
      matched_task: null,
      cloud_meta_count: 0,
      missing_local_count: 0,
      diff_local_count: 0,
      synced_identical_count: 0,
      oversized_count: 0,
      sample_missing_names: [],
      sample_diff_names: [],
      can_pull_cloud_meta: false,
    });

    const onChangePath = vi.fn();
    renderTab({ onChangePath });

    await user.click(screen.getByRole('button', { name: /选择目录/ }));
    const dialog = await screen.findByRole('dialog', { name: '选择刷新目录（本地 STRM 或网盘）' });

    const confirmBtn = within(dialog).getByRole('button', { name: '选定此目录' });
    await waitFor(() => {
      expect(confirmBtn).toBeEnabled();
    });
    await user.click(confirmBtn);

    expect(onChangePath).toHaveBeenCalledWith('/data/strm/Anime');
  });

  it('blocks cloud meta policy change callbacks when pull is unavailable', async () => {
    const user = userEvent.setup();
    const onChangeCloudMetaSync = vi.fn();
    renderTab({
      forcePath: '/E/Unmapped',
      cloudMetaSync: 'none',
      onChangeCloudMetaSync,
      inspectResult: {
        resolved_path: '/E/Unmapped',
        matched_task: null,
        cloud_meta_count: 0,
        missing_local_count: 0,
        diff_local_count: 0,
        synced_identical_count: 0,
        oversized_count: 0,
        sample_missing_names: [],
        sample_diff_names: [],
        can_pull_cloud_meta: false,
        reason: '无关联任务',
      },
    });

    const missingBtn = screen.getByRole('button', { name: '仅拉取缺失' });
    expect(missingBtn.closest('[inert]')).not.toBeNull();
    missingBtn.focus();
    await user.keyboard('{Enter}');
    expect(onChangeCloudMetaSync).not.toHaveBeenCalled();
  });
});
