import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import * as mediaQueryHooks from '../../hooks/useMediaQuery';
import type { EmbyServerConfig } from '../../types/config';
import { EmbyServersTable } from './EmbyServersTable';

function makeServer(overrides: Partial<EmbyServerConfig> = {}): EmbyServerConfig {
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

describe('EmbyServersTable', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('renders empty state when servers list is empty', async () => {
    const { container } = render(
      <EmbyServersTable
        servers={[]}
        onToggleEnabled={vi.fn(async () => {})}
        onTestServer={vi.fn(async () => {})}
        onEditServer={vi.fn()}
        onDeleteServer={vi.fn(async () => {})}
      />
    );

    expect(screen.getByText('暂未添加 Emby / Jellyfin 服务器')).toBeInTheDocument();
    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders primary and secondary servers with formatted details and wires row actions', async () => {
    const user = userEvent.setup();
    const primary = makeServer();
    const secondary = makeServer({
      id: 'emby-2',
      name: 'Emby 从节点',
      enabled: false,
      host: 'http://10.0.0.2:8096',
      public_host: '',
      time_delay: 5,
      refresh_on_strm: true,
      refresh_on_metadata: false,
      refresh_on_wash: true,
      path_mappings: [],
    });

    const onToggleEnabled = vi.fn(async () => {});
    const onTestServer = vi.fn(async () => {});
    const onEditServer = vi.fn();
    const onDeleteServer = vi.fn(async () => {});

    const { container } = render(
      <EmbyServersTable
        servers={[primary, secondary]}
        onToggleEnabled={onToggleEnabled}
        onTestServer={onTestServer}
        onEditServer={onEditServer}
        onDeleteServer={onDeleteServer}
      />
    );

    expect(screen.getByText('主 Emby')).toBeInTheDocument();
    expect(screen.getAllByText('主服')).toHaveLength(1);
    expect(screen.getByText('Emby 从节点')).toBeInTheDocument();
    expect(screen.getByText('https://emby.example.com')).toBeInTheDocument();
    expect(screen.getByText('-')).toBeInTheDocument();
    expect(screen.getByText('2s')).toBeInTheDocument();
    expect(screen.getByText('5s')).toBeInTheDocument();
    expect(screen.getByText('STRM / 元数据')).toBeInTheDocument();
    expect(screen.getByText('STRM / 洗版')).toBeInTheDocument();
    expect(screen.getByText('1 条')).toBeInTheDocument();
    expect(screen.getByText('0 条')).toBeInTheDocument();

    const primarySwitch = screen.getByRole('switch', { name: '启用服务器 主 Emby' });
    expect(primarySwitch).toHaveAttribute('aria-checked', 'true');
    await user.click(primarySwitch);
    expect(onToggleEnabled).toHaveBeenCalledWith(0, primary, false);

    const testButtons = screen.getAllByRole('button', { name: '测试连接' });
    await user.click(testButtons[1]);
    expect(onTestServer).toHaveBeenCalledWith(secondary);

    const editButtons = screen.getAllByRole('button', { name: '编辑' });
    await user.click(editButtons[0]);
    expect(onEditServer).toHaveBeenCalledWith(0, primary);

    await user.click(screen.getByRole('button', { name: '删除服务器 Emby 从节点' }));
    expect(onDeleteServer).toHaveBeenCalledWith(1, secondary);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('disables the test button and renders busy text for the server being tested', () => {
    const primary = makeServer({ id: 'emby-1', name: '主 Emby' });
    const secondary = makeServer({ id: 'emby-2', name: '从 Emby' });

    render(
      <EmbyServersTable
        servers={[primary, secondary]}
        testingServerId="emby-1"
        onToggleEnabled={vi.fn(async () => {})}
        onTestServer={vi.fn(async () => {})}
        onEditServer={vi.fn()}
        onDeleteServer={vi.fn(async () => {})}
      />
    );

    expect(screen.getByRole('button', { name: '测试中...' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '测试连接' })).toBeEnabled();
  });

  it('renders mobile list layout when useIsMobile is true and shows Jellyfin badge', () => {
    vi.spyOn(mediaQueryHooks, 'useIsMobile').mockReturnValue(true);
    const jellyfinSrv = makeServer({
      id: 'jf-1',
      name: 'Jellyfin 主服',
      server_type: 'jellyfin',
    });

    render(
      <EmbyServersTable
        servers={[jellyfinSrv]}
        onToggleEnabled={vi.fn(async () => {})}
        onTestServer={vi.fn(async () => {})}
        onEditServer={vi.fn()}
        onDeleteServer={vi.fn(async () => {})}
      />
    );

    expect(screen.queryByRole('table')).not.toBeInTheDocument();
    expect(screen.getByText('Jellyfin 主服')).toBeInTheDocument();
    expect(screen.getByText('Jellyfin')).toBeInTheDocument();
    expect(screen.getByText('延迟 2s')).toBeInTheDocument();
  });

  it('renders Jellyfin badge in desktop table view', () => {
    vi.spyOn(mediaQueryHooks, 'useIsMobile').mockReturnValue(false);
    const jellyfinSrv = makeServer({
      id: 'jf-2',
      name: 'Jellyfin 节点',
      server_type: 'jellyfin',
    });

    render(
      <EmbyServersTable
        servers={[jellyfinSrv]}
        onToggleEnabled={vi.fn(async () => {})}
        onTestServer={vi.fn(async () => {})}
        onEditServer={vi.fn()}
        onDeleteServer={vi.fn(async () => {})}
      />
    );

    expect(screen.getByRole('table')).toBeInTheDocument();
    expect(screen.getByText('Jellyfin')).toBeInTheDocument();
  });
});
