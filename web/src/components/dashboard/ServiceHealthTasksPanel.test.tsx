import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { DashboardMediaResp } from '../../types';
import { makeConfig, makeDrive, makeOverview, makeTask } from '../../test/fixtures';
import { ServiceHealthTasksPanel } from './ServiceHealthTasksPanel';

describe('ServiceHealthTasksPanel', () => {
  it('renders health status pills, task rows, navigates properly, and passes axe', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();

    const overview = makeOverview({ total_accounts: 3 });
    const config = makeConfig({
      mount_checks: [
        {
          id: 'mc-1',
          name: 'Mount 1',
          enabled: true,
          sign_file: '/mnt/gd/.ok',
          sign_file_url: '',
        },
        {
          id: 'mc-2',
          name: 'Mount 2',
          enabled: false,
          sign_file: '/mnt/gd2/.ok',
          sign_file_url: '',
        },
      ],
      rclone_targets: [
        {
          id: 'rc-1',
          name: 'Rclone Main',
          enabled: true,
          host: 'http://127.0.0.1:5572',
          endpoint: '/vfs/refresh',
          username: '',
          password: '',
          timeout_seconds: 10,
          wait_sync: false,
          mappings: [],
          regex_mappings: [],
        },
      ],
      emby_servers: [
        {
          id: 'emby-1',
          name: 'Emby Main',
          enabled: true,
          host: 'http://127.0.0.1:8096',
          public_host: '',
          api_key: 'key',
          time_delay: 0,
          refresh_on_strm: true,
          refresh_on_metadata: true,
          refresh_on_wash: true,
          path_mappings: [],
        },
      ],
    });
    const mediaData: DashboardMediaResp = {
      emby_connected: true,
      emby_summaries: [],
      latest_items: [],
      recent_added: [],
      recent_deleted: [],
      today_added_count: 0,
      today_deleted_count: 0,
    };
    const drives = [
      makeDrive({
        drive_id: 'drv-1',
        drive_name: 'Anime Drive',
        total_nodes: 4321,
      }),
    ];
    const tasks = [
      makeTask({
        id: 't-1',
        name: 'Anime Cloud Sync',
        enabled: true,
        drive_id: 'drv-1',
        strm_mode: 'cloud',
        cloud_link_type: 'cd2',
        folder_mappings: [
          {
            cloud_path: '/Anime',
            cloud_folder_id: 'f-1',
            strm_sub_dir: 'Anime',
            local_mount_path: '/mnt/gd/Anime',
          },
        ],
        strm_output_dir: '/data/strm',
        last_status: '最近成功',
      }),
      makeTask({
        id: 't-2',
        name: 'Local Mount Sync',
        enabled: false,
        drive_id: 'drv-missing',
        strm_mode: 'local',
        folder_mappings: [],
        cloud_monitor_path: '/Movies',
        strm_output_dir: '/data/strm/Movies',
        last_status: '',
      }),
    ];

    const { container } = render(
      <ServiceHealthTasksPanel
        overview={overview}
        config={config}
        mediaData={mediaData}
        drives={drives}
        tasks={tasks}
        onNavigate={onNavigate}
      />
    );

    // Health pills
    expect(screen.getByRole('button', { name: 'Google 3 · 已配置' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '哨兵 1 · 已启用' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Rclone 1 · 已启用' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Emby 1 · 在线' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Local Mount Sync · 已停用' })).toBeInTheDocument();
    expect(container.querySelectorAll('[data-status-icon="on"]').length).toBeGreaterThan(0);
    expect(container.querySelectorAll('[data-status-icon="off"]').length).toBeGreaterThan(0);

    // Task rows
    expect(screen.getByText('cd2')).toBeInTheDocument();
    expect(screen.getByText('/Anime → /data/strm/Anime')).toBeInTheDocument();
    expect(screen.getByText('Anime Drive · 4,321')).toBeInTheDocument();
    expect(screen.getByText('最近成功')).toBeInTheDocument();

    expect(screen.getByText('LOCAL 挂载')).toBeInTheDocument();
    expect(screen.getByText('/Movies → /data/strm/Movies')).toBeInTheDocument();
    expect(screen.getByText('drv-missing')).toBeInTheDocument();
    expect(screen.getByText('就绪')).toBeInTheDocument();

    // Health pill navigation
    await user.click(screen.getByRole('button', { name: 'Google 3 · 已配置' }));
    await user.click(screen.getByRole('button', { name: '哨兵 1 · 已启用' }));
    await user.click(screen.getByRole('button', { name: 'Rclone 1 · 已启用' }));
    await user.click(screen.getByRole('button', { name: 'Emby 1 · 在线' }));
    await user.click(screen.getByRole('button', { name: '运行日志' }));

    expect(onNavigate).toHaveBeenNthCalledWith(1, 'accounts');
    expect(onNavigate).toHaveBeenNthCalledWith(2, 'storage');
    expect(onNavigate).toHaveBeenNthCalledWith(3, 'storage');
    expect(onNavigate).toHaveBeenNthCalledWith(4, 'emby');
    expect(onNavigate).toHaveBeenNthCalledWith(5, 'logs');

    // Clicking task button navigates once (stopPropagation prevents duplicate row click)
    onNavigate.mockClear();
    await user.click(screen.getByRole('button', { name: 'Anime Cloud Sync · 已启用' }));
    expect(onNavigate).toHaveBeenCalledTimes(1);
    expect(onNavigate).toHaveBeenCalledWith('tasks');

    // Clicking table cell in row also navigates to tasks
    onNavigate.mockClear();
    await user.click(screen.getByText('最近成功'));
    expect(onNavigate).toHaveBeenCalledTimes(1);
    expect(onNavigate).toHaveBeenCalledWith('tasks');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders empty state row when tasks list is empty', () => {
    render(
      <ServiceHealthTasksPanel
        overview={null}
        config={makeConfig()}
        mediaData={null}
        drives={[]}
        tasks={[]}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getByRole('button', { name: 'Google 0 · 未配置' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '哨兵 0 · 未启用' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Rclone 0 · 未启用' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Emby 0 · 未连接' })).toBeInTheDocument();
    expect(screen.getByText('暂未配置同步任务')).toBeInTheDocument();
  });
});
