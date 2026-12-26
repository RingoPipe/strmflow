import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { AccountHealthSnapshot } from '../../types/accounts';
import type { DashboardMediaResp } from '../../types/dashboard';
import type { PendingApprovalBatch } from '../../types/tasks';
import { makeConfig, makeDrive, makeOverview, makeTask } from '../../test/fixtures';
import { DashboardKpiGrid } from './DashboardKpiGrid';

const CONNECTED_MEDIA: DashboardMediaResp = {
  emby_connected: true,
  emby_summaries: [],
  latest_items: [],
  recent_added: [
    {
      id: 1,
      created_at: '2026-05-01T10:00:00Z',
      task_id: 't1',
      task_name: 'Anime',
      action: 'added',
      media_title: 'Frieren',
      episode_label: 'S01E01',
      file_name: 'S01E01.mkv',
      rel_path: '/Anime/S01E01.mkv',
      file_size: 1024,
      meta_gc_count: 0,
    },
  ],
  recent_deleted: [],
  today_added_count: 14,
  today_deleted_count: 3,
};

describe('DashboardKpiGrid', () => {
  it('renders hero metrics, all-clear attention state, navigates on clicks, and passes axe', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();
    const overview = makeOverview({
      active_watches: 2,
      total_drives: 4,
      total_accounts: 6,
      enabled_tasks: 3,
      total_tasks: 5,
    });
    const config = makeConfig({
      server: {
        ...makeConfig().server,
        debounce_seconds: 12,
      },
      emby_servers: [
        {
          id: 'e1',
          name: 'Emby 1',
          enabled: true,
          host: 'http://emby:8096',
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

    const { container } = render(
      <DashboardKpiGrid
        overview={overview}
        config={config}
        mediaData={CONNECTED_MEDIA}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        totalSeries={42}
        totalEpisodes={1234}
        totalMovies={98}
        activeIntegrations={3}
        onNavigate={onNavigate}
      />
    );

    expect(screen.getByText('运行正常')).toBeInTheDocument();
    expect(screen.getByText('1,234')).toBeInTheDocument();
    expect(screen.getByText('剧集 42 部 · 电影 98 部')).toBeInTheDocument();
    expect(screen.getByText('+14')).toBeInTheDocument();
    expect(screen.getByText('-3')).toBeInTheDocument();
    expect(screen.getByText('近期待查：新增 1 · 删除 0')).toBeInTheDocument();
    expect(screen.getByText('防抖 12s · 授权账号 6')).toBeInTheDocument();
    expect(screen.getByText('任务 3/5 · 联动 3 项')).toBeInTheDocument();
    expect(screen.getByText('当前没有需要处理的事项')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /Emby 媒体库规模/ }));
    expect(onNavigate).toHaveBeenCalledWith('emby');

    await user.click(screen.getByRole('button', { name: /今日媒体变更/ }));
    expect(onNavigate).toHaveBeenCalledWith('records');

    await user.click(screen.getByRole('button', { name: /Push 通道与同步任务/ }));
    expect(onNavigate).toHaveBeenCalledWith('tasks');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('surfaces real attention items for approvals, unhealthy accounts, failed tasks, offline Emby, and empty drives', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();
    const onOpenApprovalsModal = vi.fn();

    const approvals: PendingApprovalBatch[] = [
      {
        id: 'batch-1',
        task_id: 't1',
        task_name: 'Anime',
        created_at: '2026-05-01T10:00:00Z',
        reason: 'circuit_breaker',
        delete_strm_paths: ['/Anime/a.strm'],
        delete_folder_paths: [],
      },
    ];
    const accountHealth: AccountHealthSnapshot[] = [
      {
        account_id: 'a1',
        status: 'dead',
        inflight: 0,
        total_requests: 10,
        total_errors: 5,
        avg_latency_ms: 100,
        consecutive_failures: 5,
        cooldown_remaining_secs: 0,
        denied_drives: [],
      },
      {
        account_id: 'a2',
        status: 'cooling',
        inflight: 0,
        total_requests: 10,
        total_errors: 2,
        avg_latency_ms: 100,
        consecutive_failures: 1,
        cooldown_remaining_secs: 30,
        denied_drives: [],
      },
    ];

    const config = makeConfig({
      emby_servers: [
        {
          id: 'e1',
          name: 'Emby 1',
          enabled: true,
          host: 'http://emby:8096',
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

    render(
      <DashboardKpiGrid
        overview={makeOverview({ total_drives: 0 })}
        config={config}
        mediaData={{ ...CONNECTED_MEDIA, emby_connected: false }}
        drives={[]}
        tasks={[makeTask({ enabled: true, last_status: '同步失败: timeout' })]}
        approvals={approvals}
        accountHealth={accountHealth}
        totalSeries={0}
        totalEpisodes={0}
        totalMovies={0}
        activeIntegrations={1}
        onNavigate={onNavigate}
        onOpenApprovalsModal={onOpenApprovalsModal}
      />
    );

    expect(screen.getByText('存在异常需处理')).toBeInTheDocument();
    expect(screen.getByText('6 项')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /防炸库熔断审批/ }));
    expect(onOpenApprovalsModal).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: /Google 账号授权异常/ }));
    expect(onNavigate).toHaveBeenCalledWith('accounts');

    await user.click(screen.getByRole('button', { name: /账号触发限流冷却/ }));
    expect(onNavigate).toHaveBeenCalledWith('accounts');

    await user.click(screen.getByRole('button', { name: /同步任务执行异常/ }));
    expect(onNavigate).toHaveBeenCalledWith('tasks');

    await user.click(screen.getByRole('button', { name: /Emby 服务器未连通/ }));
    expect(onNavigate).toHaveBeenCalledWith('emby');

    await user.click(screen.getByRole('button', { name: /尚未配置云盘目录树/ }));
    expect(onNavigate).toHaveBeenCalledWith('drives');
  });

  it('renders fallback placeholders when Emby is disconnected and overview/mediaData are null', () => {
    render(
      <DashboardKpiGrid
        overview={null}
        config={makeConfig()}
        mediaData={null}
        totalSeries={0}
        totalEpisodes={0}
        totalMovies={0}
        activeIntegrations={0}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getByText('-')).toBeInTheDocument();
    expect(screen.getByText('暂未接入 Emby 服务器')).toBeInTheDocument();
    expect(screen.getByText('+0')).toBeInTheDocument();
    expect(screen.getByText('-0')).toBeInTheDocument();
    expect(screen.getByText('任务 0/0 · 联动 0 项')).toBeInTheDocument();
  });

  it('renders shimmer metric skeletons when loadingMedia or loadingOverview is true with null data', async () => {
    const { container } = render(
      <DashboardKpiGrid
        overview={null}
        config={makeConfig()}
        mediaData={null}
        loadingMedia={true}
        loadingOverview={true}
        totalSeries={0}
        totalEpisodes={0}
        totalMovies={0}
        activeIntegrations={0}
        onNavigate={vi.fn()}
      />
    );

    const statuses = screen.getAllByRole('status');
    expect(statuses).toHaveLength(3);
    statuses.forEach((el) => expect(el).toHaveAttribute('aria-busy', 'true'));
    expect(screen.queryByText('暂未接入 Emby 服务器')).not.toBeInTheDocument();
    expect(screen.queryByText('+0')).not.toBeInTheDocument();
    expect(container.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThanOrEqual(6);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('surfaces warning attention item when accounts are restricted and navigates to accounts', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();

    render(
      <DashboardKpiGrid
        overview={makeOverview({ total_drives: 1 })}
        config={makeConfig()}
        mediaData={CONNECTED_MEDIA}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        accountHealth={[
          {
            account_id: 'sa-restricted',
            status: 'restricted',
            inflight: 0,
            total_requests: 25,
            total_errors: 2,
            avg_latency_ms: 90,
            consecutive_failures: 1,
            cooldown_remaining_secs: 0,
            denied_drives: ['drv-1'],
          },
        ]}
        totalSeries={1}
        totalEpisodes={10}
        totalMovies={2}
        activeIntegrations={0}
        onNavigate={onNavigate}
      />
    );

    expect(screen.getByText('账号存在网盘访问受限')).toBeInTheDocument();
    expect(screen.getByText('1 个账号在部分网盘读取受限')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /账号存在网盘访问受限/ }));
    expect(onNavigate).toHaveBeenCalledWith('accounts');
  });

  it('supports keyboard activation, exposes landmarks/lists/severity prefixes, and passes axe with attention items', async () => {
    const user = userEvent.setup();
    const onNavigate = vi.fn();

    const { container } = render(
      <DashboardKpiGrid
        overview={makeOverview({
          total_drives: 0,
          recent_failed_workflows: 2,
          failed_mounts: [
            {
              rule_id: 'mount-1',
              rule_name: 'CloudA',
              healthy: false,
              error: 'timeout',
              checked_at: '2026-05-01T10:00:00Z',
            },
          ],
        })}
        config={makeConfig()}
        mediaData={CONNECTED_MEDIA}
        drives={[]}
        tasks={[makeTask()]}
        totalSeries={3}
        totalEpisodes={30}
        totalMovies={5}
        activeIntegrations={1}
        onNavigate={onNavigate}
      />
    );

    expect(screen.getByRole('region', { name: '运行状态与关键指标' })).toBeInTheDocument();
    expect(screen.getByRole('region', { name: '需要处理' })).toBeInTheDocument();

    const listItems = screen.getAllByRole('listitem');
    expect(listItems).toHaveLength(3);

    const mountBtn = screen.getByRole('button', { name: /异常：.*云盘挂载点掉盘异常/ });
    const workflowBtn = screen.getByRole('button', { name: /待关注：.*工作流执行失败/ });
    const drivesBtn = screen.getByRole('button', { name: /提示：.*尚未配置云盘目录树/ });

    mountBtn.focus();
    await user.keyboard('{Enter}');
    expect(onNavigate).toHaveBeenCalledWith('storage');

    workflowBtn.focus();
    await user.keyboard(' ');
    expect(onNavigate).toHaveBeenCalledWith('workflows');

    drivesBtn.focus();
    await user.keyboard('{Enter}');
    expect(onNavigate).toHaveBeenCalledWith('drives');

    const heroEmbyBtn = screen.getByRole('button', { name: /Emby 媒体库规模/ });
    heroEmbyBtn.focus();
    await user.keyboard('{Enter}');
    expect(onNavigate).toHaveBeenCalledWith('emby');

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders partial skeletons independently for loadingMedia vs loadingOverview', () => {
    const { rerender } = render(
      <DashboardKpiGrid
        overview={makeOverview({ active_watches: 2, total_drives: 3 })}
        config={makeConfig()}
        mediaData={null}
        loadingMedia={true}
        loadingOverview={false}
        totalSeries={0}
        totalEpisodes={0}
        totalMovies={0}
        activeIntegrations={1}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getAllByRole('status')).toHaveLength(2);
    expect(screen.getByText('Push 通道与同步任务')).toBeInTheDocument();

    rerender(
      <DashboardKpiGrid
        overview={null}
        config={makeConfig()}
        mediaData={CONNECTED_MEDIA}
        loadingMedia={false}
        loadingOverview={true}
        totalSeries={10}
        totalEpisodes={100}
        totalMovies={5}
        activeIntegrations={1}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getAllByRole('status')).toHaveLength(1);
    expect(screen.getByText('Emby 媒体库规模')).toBeInTheDocument();
    expect(screen.getByText('今日媒体变更')).toBeInTheDocument();
  });

  it('guards NaN/Infinity/negative KPI counts, applies tabular-nums to Emby subtitle, and passes axe', async () => {
    const { container } = render(
      <DashboardKpiGrid
        overview={makeOverview({
          uptime_display: '   ',
          total_indexed_nodes: Number.NaN,
          total_accounts: -4,
          active_watches: Number.POSITIVE_INFINITY,
          total_drives: -2,
          enabled_tasks: Number.NaN,
          total_tasks: Number.POSITIVE_INFINITY,
        })}
        config={makeConfig({
          server: {
            ...makeConfig().server,
            debounce_seconds: -10,
          },
        })}
        mediaData={{
          ...CONNECTED_MEDIA,
          today_added_count: Number.NaN,
          today_deleted_count: -7,
          recent_added: null as unknown as DashboardMediaResp['recent_added'],
          recent_deleted: undefined as unknown as DashboardMediaResp['recent_deleted'],
        }}
        totalSeries={Number.NaN}
        totalEpisodes={Number.POSITIVE_INFINITY}
        totalMovies={-3}
        activeIntegrations={Number.NaN}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getByText('连续运行 -')).toBeInTheDocument();
    expect(screen.getByText('已索引 0 节点')).toBeInTheDocument();
    expect(screen.getByText('防抖 0s · 授权账号 0')).toBeInTheDocument();
    const embySubtitle = screen.getByText('剧集 0 部 · 电影 0 部');
    expect(embySubtitle).toHaveClass('tabular-nums');
    expect(screen.getByText('+0')).toBeInTheDocument();
    expect(screen.getByText('-0')).toBeInTheDocument();
    expect(screen.getByText('近期待查：新增 0 · 删除 0')).toBeInTheDocument();
    expect(screen.getByText('任务 0/0 · 联动 0 项')).toBeInTheDocument();

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
