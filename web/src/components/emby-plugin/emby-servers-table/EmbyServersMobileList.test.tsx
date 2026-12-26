import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { EmbyServerConfig } from '../../../types/config';
import { EmbyServersMobileList } from './EmbyServersMobileList';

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

describe('EmbyServersMobileList', () => {
  it('renders empty state when there are no servers', () => {
    render(
      <EmbyServersMobileList
        servers={[]}
        onToggleEnabled={vi.fn(async () => {})}
        onTestServer={vi.fn(async () => {})}
        onEditServer={vi.fn()}
        onDeleteServer={vi.fn(async () => {})}
      />
    );

    expect(screen.getByText('暂未添加 Emby / Jellyfin 服务器')).toBeInTheDocument();
  });

  it('renders mobile cards, hides optional public host when empty, and wires actions', async () => {
    const user = userEvent.setup();
    const primary = makeServer();
    const secondary = makeServer({
      id: 'emby-2',
      name: '从 Emby',
      server_type: 'jellyfin',
      enabled: false,
      host: 'http://10.0.0.2:8096',
      public_host: '',
      time_delay: 5,
      path_mappings: [],
    });

    const onToggleEnabled = vi.fn(async () => {});
    const onTestServer = vi.fn(async () => {});
    const onEditServer = vi.fn();
    const onDeleteServer = vi.fn(async () => {});

    render(
      <EmbyServersMobileList
        servers={[primary, secondary]}
        testingServerId="emby-1"
        onToggleEnabled={onToggleEnabled}
        onTestServer={onTestServer}
        onEditServer={onEditServer}
        onDeleteServer={onDeleteServer}
      />
    );

    expect(screen.getByText('主 Emby')).toBeInTheDocument();
    expect(screen.getAllByText('主服')).toHaveLength(1);
    expect(screen.getByText('公网：https://emby.example.com')).toBeInTheDocument();
    expect(screen.getByText('延迟 2s')).toBeInTheDocument();
    expect(screen.getByText('1 条映射')).toBeInTheDocument();
    expect(screen.getByText('0 条映射')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '测试中...' })).toBeDisabled();

    await user.click(screen.getByRole('switch', { name: '启用服务器 主 Emby' }));
    expect(onToggleEnabled).toHaveBeenCalledWith(0, primary, false);

    await user.click(screen.getByRole('button', { name: '测试连接' }));
    expect(onTestServer).toHaveBeenCalledWith(secondary);

    const editButtons = screen.getAllByRole('button', { name: '编辑' });
    await user.click(editButtons[1]);
    expect(onEditServer).toHaveBeenCalledWith(1, secondary);

    await user.click(screen.getByRole('button', { name: '删除服务器 从 Emby' }));
    expect(onDeleteServer).toHaveBeenCalledWith(1, secondary);
  });
});
