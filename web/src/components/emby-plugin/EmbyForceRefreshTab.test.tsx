import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { EmbyServerConfig } from '../../types';
import { EmbyForceRefreshTab } from './EmbyForceRefreshTab';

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

function renderTab(overrides: Partial<React.ComponentProps<typeof EmbyForceRefreshTab>> = {}) {
  const callbacks = {
    onChangeServerId: vi.fn(),
    onChangePath: vi.fn(),
    onChangeReplaceAllMeta: vi.fn(),
    onChangeReplaceAllImages: vi.fn(),
    onChangeSyncExternalSubtitles: vi.fn(),
    onChangeExtractMissingMediaInfo: vi.fn(),
    onForceRefresh: vi.fn(async () => {}),
  };

  const view = render(
    <EmbyForceRefreshTab
      servers={[makeServer()]}
      forceServerId=""
      forcePath=""
      replaceAllMeta={false}
      replaceAllImages={true}
      syncExternalSubtitles={false}
      extractMissingMediaInfo={false}
      forcing={false}
      forceLogs={[]}
      {...callbacks}
      {...overrides}
    />
  );

  return { ...view, ...callbacks };
}

describe('EmbyForceRefreshTab', () => {
  it('wires target server select, path input, refresh option switches, and submit button with zero axe violations', async () => {
    const user = userEvent.setup();
    const {
      container,
      onChangeServerId,
      onChangePath,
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

    const metaSwitch = screen.getByRole('switch', { name: /覆盖现有元数据/ });
    const imgSwitch = screen.getByRole('switch', { name: /重刷海报图片/ });
    const subSwitch = screen.getByRole('switch', { name: /同步外挂字幕/ });
    const extractSwitch = screen.getByRole('switch', { name: /顺带提取缺失的媒体信息/ });
    expect(metaSwitch).toHaveAttribute('aria-checked', 'false');
    expect(imgSwitch).toHaveAttribute('aria-checked', 'true');
    expect(subSwitch).toHaveAttribute('aria-checked', 'false');
    expect(extractSwitch).toHaveAttribute('aria-checked', 'false');

    await user.click(metaSwitch);
    expect(onChangeReplaceAllMeta).toHaveBeenCalledWith(true);

    await user.click(imgSwitch);
    expect(onChangeReplaceAllImages).toHaveBeenCalledWith(false);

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
    const { container, rerender } = renderTab({ forceLogs: [] });

    const logRegion = screen.getByRole('log');
    expect(logRegion).toHaveAttribute('aria-live', 'polite');
    expect(logRegion).toHaveAttribute('aria-atomic', 'false');
    expect(logRegion).toHaveTextContent('');

    const refreshBtn = screen.getByRole('button', { name: /立即刷新/ });
    refreshBtn.focus();

    rerender(
      <EmbyForceRefreshTab
        servers={[makeServer()]}
        forceServerId=""
        forcePath="/mnt/strm/Anime"
        replaceAllMeta={false}
        replaceAllImages={true}
        syncExternalSubtitles={false}
        extractMissingMediaInfo={false}
        forcing={false}
        forceLogs={['[OK] 主 Emby refreshed /mnt/strm/Anime']}
        onChangeServerId={vi.fn()}
        onChangePath={vi.fn()}
        onChangeReplaceAllMeta={vi.fn()}
        onChangeReplaceAllImages={vi.fn()}
        onChangeSyncExternalSubtitles={vi.fn()}
        onChangeExtractMissingMediaInfo={vi.fn()}
        onForceRefresh={vi.fn(async () => {})}
      />
    );

    expect(screen.getByRole('log')).toBe(logRegion);
    expect(logRegion).toHaveTextContent('[OK] 主 Emby refreshed /mnt/strm/Anime');
    expect(document.activeElement).toBe(refreshBtn);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
