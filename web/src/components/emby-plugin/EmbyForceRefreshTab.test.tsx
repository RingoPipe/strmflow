import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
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
});
