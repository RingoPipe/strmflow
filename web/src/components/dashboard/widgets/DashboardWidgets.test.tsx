import { act, fireEvent, render, screen } from '@testing-library/react';
import axe from 'axe-core';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { resetActiveJobsStore, setActiveJobsSnapshot } from '../../../stores/activeJobsStore';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { installFetchRouter, makeConfig, makeDrive, makeOverview } from '../../../test/fixtures';
import type { DashboardMediaResp, MediaActivityRecord } from '../../../types/dashboard';
import { ActiveJobsWidget } from './ActiveJobsWidget';
import { AttentionWidget } from './AttentionWidget';
import { DriveChannelsWidget } from './DriveChannelsWidget';
import { HeroWidget } from './HeroWidget';
import { MergedActivityWidget } from './MergedActivityWidget';
import { MountProbeWidget } from './MountProbeWidget';
import { PoolHealthWidget } from './PoolHealthWidget';
import { PosterWallWidget } from './PosterWallWidget';
import { QuickActionsWidget } from './QuickActionsWidget';
import { RecentAddedWidget } from './RecentAddedWidget';
import { RecentDeletedWidget } from './RecentDeletedWidget';
import { SyncBatchesWidget } from './SyncBatchesWidget';

const sampleAdded: MediaActivityRecord[] = [
  {
    id: 11,
    created_at: '2026-06-01T10:00:00Z',
    task_id: 't1',
    task_name: '4K 剧集同步',
    action: 'added',
    media_title: 'Severance',
    episode_label: 'S02E10',
    file_name: 'Severance.S02E10.mkv',
    rel_path: '/TV/Severance/Season 2/Severance.S02E10.mkv',
    file_size: 4 * 1024 * 1024 * 1024,
    meta_gc_count: 0,
    poster_url: '/api/emby/poster?id=11',
    emby_web_url: 'https://emby.example.com/item/11',
  },
  {
    id: 12,
    created_at: '2026-06-01T09:00:00Z',
    task_id: 't1',
    task_name: '动漫主盘',
    action: 'updated',
    media_title: 'Frieren',
    episode_label: 'S01E28',
    file_name: 'Frieren.S01E28.mkv',
    rel_path: '/Anime/Frieren.S01E28.mkv',
    file_size: 2 * 1024 * 1024 * 1024,
    meta_gc_count: 0,
  },
];

const sampleDeleted: MediaActivityRecord[] = [
  {
    id: 21,
    created_at: '2026-06-01T08:30:00Z',
    task_id: 't2',
    task_name: '动漫主盘',
    action: 'deleted',
    media_title: 'Old Show',
    episode_label: 'S01E01',
    file_name: 'Old.Show.S01E01.mkv',
    rel_path: '/Anime/Old.Show.S01E01.mkv',
    file_size: 1024 * 1024 * 1024,
    meta_gc_count: 1,
  },
  {
    id: 22,
    created_at: '2026-06-01T07:30:00Z',
    task_id: 't2',
    task_name: '动漫主盘',
    action: 'spared',
    media_title: 'Protected Show',
    episode_label: 'S01E02',
    file_name: 'Protected.S01E02.mkv',
    rel_path: '/Anime/Protected.S01E02.mkv',
    file_size: 0,
    meta_gc_count: 0,
  },
];

const sampleMedia: DashboardMediaResp = {
  emby_connected: true,
  emby_summaries: [
    {
      server_id: 'e1',
      server_name: 'Emby',
      public_host: 'https://emby.example.com',
      emby_server_uid: 'uid-1',
      movie_count: 20,
      series_count: 8,
      episode_count: 320,
      libraries: [
        { name: 'Movies', item_id: 'l1', locations: ['/movies'] },
        { name: 'Anime', item_id: 'l2', locations: ['/anime'] },
      ],
    },
  ],
  latest_items: [
    {
      server_id: 'e1',
      server_name: 'Emby',
      emby_server_uid: 'uid-1',
      item_id: 'i1',
      name: 'Dune',
      item_type: 'Movie',
      year: 2024,
      library_id: 'l1',
      library_name: 'Movies',
      date_created: '2026-06-01T10:00:00Z',
      has_primary_image: false,
      emby_web_url: 'https://emby.example.com/item/1',
    },
    {
      server_id: 'e1',
      server_name: 'Emby',
      emby_server_uid: 'uid-1',
      item_id: 'i2',
      name: 'Frieren',
      item_type: 'Series',
      year: 2023,
      library_id: 'l2',
      library_name: 'Anime',
      date_created: '2026-06-01T09:00:00Z',
      has_primary_image: false,
      emby_web_url: 'https://emby.example.com/item/2',
    },
  ],
  recent_added: sampleAdded,
  recent_deleted: sampleDeleted,
  today_added_count: 14,
  today_deleted_count: 2,
};

const sampleBatchHistory = [
  [
    '2026-06-01T10:00:00Z',
    {
      task_id: 't1',
      task_name: 'Movies Sync',
      mode: 'incremental',
      dry_run: false,
      duration_ms: 1500,
      strm_created: 5,
      strm_updated: 1,
      strm_deleted: 0,
      folders_fast_deleted: 0,
      meta_downloaded: 2,
      meta_uploaded: 0,
      meta_deleted_or_gc: 0,
      duplicate_siblings_spared: 0,
      wash_upgrades_refreshed: 0,
      circuit_breaker_triggered: false,
      pending_approval_id: null,
      sample_actions: [],
      errors: [],
    },
  ],
  [
    '2026-06-01T09:30:00Z',
    {
      task_id: 't2',
      task_name: 'Anime Sync',
      mode: 'full',
      dry_run: false,
      duration_ms: 2800,
      strm_created: 0,
      strm_updated: 0,
      strm_deleted: 4,
      folders_fast_deleted: 0,
      meta_downloaded: 0,
      meta_uploaded: 0,
      meta_deleted_or_gc: 1,
      duplicate_siblings_spared: 0,
      wash_upgrades_refreshed: 0,
      circuit_breaker_triggered: true,
      pending_approval_id: 'ap-1',
      sample_actions: [],
      errors: ['circuit breaker triggered'],
    },
  ],
] as [string, import('../../../types/tasks').SyncExecutionStats][];

describe('Dashboard modular widgets', () => {
  beforeEach(() => {
    resetActiveJobsStore();
  });

  it('renders HeroWidget across aura, strip, and cards variants including loading and disconnected states', () => {
    const onNavigate = vi.fn();
    const overview = makeOverview({ uptime_display: '3d 2h', total_indexed_nodes: 5000 });
    const baseProps = {
      overview,
      debounceSeconds: 5,
      mediaData: sampleMedia,
      showMediaSkeleton: false,
      showOverviewSkeleton: false,
      totalSeries: 8,
      totalEpisodes: 320,
      totalMovies: 20,
      activeIntegrations: 3,
      statusMeta: { dotClassName: 'bg-surface-success-solid', label: '运行正常' },
      onNavigate,
    };

    const { rerender } = render(<HeroWidget {...baseProps} variant="strip" />);
    expect(screen.getByText('3d 2h')).toBeInTheDocument();
    expect(screen.getByText('连续运行')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: /Emby 媒体库规模/ }));
    expect(onNavigate).toHaveBeenCalledWith('emby');

    rerender(
      <HeroWidget
        {...baseProps}
        variant="strip"
        mediaData={{ ...sampleMedia, emby_connected: false }}
        showMediaSkeleton={true}
        showOverviewSkeleton={true}
      />
    );
    expect(screen.getByText('暂未接入 Emby')).toBeInTheDocument();

    rerender(<HeroWidget {...baseProps} variant="cards" />);
    fireEvent.click(screen.getByRole('button', { name: /今日媒体变更/ }));
    expect(onNavigate).toHaveBeenCalledWith('records');

    rerender(
      <HeroWidget
        {...baseProps}
        variant="cards"
        mediaData={{ ...sampleMedia, emby_connected: false }}
        showMediaSkeleton={true}
        showOverviewSkeleton={true}
      />
    );
    expect(screen.getByText('暂未接入 Emby 服务器')).toBeInTheDocument();

    rerender(<HeroWidget {...baseProps} variant="aura" />);
    fireEvent.click(screen.getByRole('button', { name: /Push 通道与同步任务/ }));
    expect(onNavigate).toHaveBeenCalledWith('tasks');
  });

  it('renders AttentionWidget standard and compact variants for both standby and alert states', () => {
    const onAction = vi.fn();
    const { rerender } = render(
      <AttentionWidget
        variant="compact"
        attentionItems={[]}
        totalDrives={2}
        enabledTasks={4}
        activeIntegrations={1}
      />
    );
    expect(screen.getByText('当前没有需要处理的事项')).toBeInTheDocument();

    rerender(
      <AttentionWidget
        variant="compact"
        attentionItems={[
          { key: 'a1', title: '云盘挂载点掉盘异常', detail: 'mnt-1 失败', tone: 'bad', onAction },
          {
            key: 'a2',
            title: '账号触发限流冷却',
            detail: '1 个账号冷却中',
            tone: 'warn',
            onAction,
          },
        ]}
        totalDrives={2}
        enabledTasks={4}
        activeIntegrations={1}
      />
    );
    fireEvent.click(screen.getByRole('button', { name: /云盘挂载点掉盘异常/ }));
    expect(onAction).toHaveBeenCalledTimes(1);
  });

  it('renders ActiveJobsWidget idle, paused, cancelling, minimal, and progress variants with controls', async () => {
    const pauseSpy = vi.fn(() => ({ ok: true }));
    const resumeSpy = vi.fn(() => ({ ok: true }));
    const cancelSpy = vi.fn(() => ({ ok: true }));
    installFetchRouter({
      'POST /api/jobs/job-1/pause': pauseSpy,
      'POST /api/jobs/job-2/resume': resumeSpy,
      'POST /api/jobs/job-1/cancel': cancelSpy,
    });

    const onNavigate = vi.fn();
    const { rerender } = render(
      <ConfirmProvider>
        <ActiveJobsWidget variant="progress" onNavigate={onNavigate} />
      </ConfirmProvider>
    );
    expect(screen.getByText('当前无运行中的后台任务')).toBeInTheDocument();

    act(() => {
      setActiveJobsSnapshot([
        {
          id: 'job-1',
          kind: 'task_sync',
          target_id: 't1',
          target_name: 'Movies Sync',
          action_label: '增量同步',
          phase: '生成 STRM',
          processed: 40,
          total: 100,
          started_at: '2026-06-01T10:00:00Z',
          elapsed_seconds: 25,
          state: 'running',
        },
        {
          id: 'job-2',
          kind: 'tree_pull',
          target_id: 'd1',
          target_name: 'Anime Drive',
          action_label: '全量拉取',
          phase: '暂停等待',
          processed: 120,
          total: null,
          started_at: '2026-06-01T10:00:00Z',
          elapsed_seconds: 60,
          state: 'paused',
        },
        {
          id: 'job-3',
          kind: 'drive_dedupe',
          target_id: 'd2',
          target_name: 'Cleanup Drive',
          action_label: '重名整理',
          phase: '收尾中',
          processed: 10,
          total: 20,
          started_at: '2026-06-01T10:00:00Z',
          elapsed_seconds: 15,
          state: 'cancelling',
        },
      ]);
    });

    expect(screen.getByText('Movies Sync')).toBeInTheDocument();
    expect(screen.getByText('已暂停')).toBeInTheDocument();
    expect(screen.getByText('正在停止')).toBeInTheDocument();

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '暂停任务 Movies Sync' }));
    });
    expect(pauseSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '继续任务 Anime Drive' }));
    });
    expect(resumeSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '停止任务 Movies Sync' }));
    });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: '确认停止' }));
    });
    expect(cancelSpy).toHaveBeenCalledTimes(1);

    rerender(
      <ConfirmProvider>
        <ActiveJobsWidget variant="minimal" onNavigate={onNavigate} />
      </ConfirmProvider>
    );
    expect(screen.getByText('40%')).toBeInTheDocument();
    expect(screen.getByText('120')).toBeInTheDocument();
  });

  it('renders PosterWallWidget compact and grid variants with library filters and scroll controls', () => {
    const onNavigate = vi.fn();
    const { rerender } = render(
      <PosterWallWidget
        variant="compact"
        mediaData={sampleMedia}
        loadingMedia={false}
        allLibraries={['Movies', 'Anime']}
        onNavigate={onNavigate}
      />
    );
    fireEvent.click(screen.getByRole('button', { name: 'Anime' }));
    expect(screen.getByRole('link', { name: /Frieren/ })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Dune/ })).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '向右滚动海报' }));
    fireEvent.click(screen.getByRole('button', { name: '向左滚动海报' }));

    rerender(
      <PosterWallWidget
        variant="grid"
        mediaData={sampleMedia}
        loadingMedia={false}
        allLibraries={['Movies', 'Anime']}
        onNavigate={onNavigate}
      />
    );
    expect(screen.getByRole('link', { name: /Frieren/ })).toBeInTheDocument();

    rerender(
      <PosterWallWidget
        variant="compact"
        mediaData={{ ...sampleMedia, emby_connected: false, latest_items: [] }}
        loadingMedia={false}
        allLibraries={[]}
        onNavigate={onNavigate}
      />
    );
    expect(screen.getByText(/暂未连接/)).toBeInTheDocument();
  });

  it('renders RecentAddedWidget, RecentDeletedWidget, and MergedActivityWidget in compact and detailed modes', () => {
    const onNavigate = vi.fn();
    const { rerender } = render(
      <div>
        <RecentAddedWidget
          variant="compact"
          records={sampleAdded}
          isLoading={false}
          onNavigate={onNavigate}
        />
        <RecentDeletedWidget
          variant="compact"
          records={sampleDeleted}
          isLoading={false}
          onNavigate={onNavigate}
        />
        <MergedActivityWidget
          variant="compact"
          recentAdded={sampleAdded}
          recentDeleted={sampleDeleted}
          isLoading={false}
          onNavigate={onNavigate}
        />
      </div>
    );

    expect(screen.getAllByRole('img', { name: 'Severance' }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('link', { name: /Severance/ }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('img', { name: '新增入库' }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('img', { name: '洗版更新' }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('img', { name: '同名保护' }).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('img', { name: '单集移除' }).length).toBeGreaterThan(0);

    fireEvent.click(screen.getAllByRole('button', { name: '路径' })[0]);
    expect(screen.getByText('/TV/Severance/Season 2/Severance.S02E10.mkv')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: /删除/ }));
    rerender(
      <MergedActivityWidget
        variant="detailed"
        recentAdded={sampleAdded}
        recentDeleted={sampleDeleted}
        isLoading={false}
        onNavigate={onNavigate}
      />
    );
    expect(screen.getByText('Old Show')).toBeInTheDocument();

    rerender(
      <MergedActivityWidget
        variant="detailed"
        recentAdded={[]}
        recentDeleted={[]}
        isLoading={true}
        onNavigate={onNavigate}
      />
    );
    expect(screen.getByText('加载入库与变更动态...')).toBeInTheDocument();
  });

  it('renders DriveChannels, PoolHealth, SyncBatches, MountProbe, and QuickActions widgets and passes axe', async () => {
    const syncSpy = vi.fn(() => ({ message: '已触发全盘增量同步' }));
    installFetchRouter({
      'POST /api/actions/sync-all-incremental': syncSpy,
    });

    const onNavigate = vi.fn();
    const onOpenApprovalsModal = vi.fn();
    const drives = [
      makeDrive({
        drive_id: 'd1',
        drive_name: '日漫主盘',
        total_nodes: 24000,
        watch_channel_id: 'ch-1',
      }),
      makeDrive({
        drive_id: 'd2',
        drive_name: '欧美剧盘',
        total_nodes: 12000,
        watch_channel_id: '',
      }),
    ];
    const config = makeConfig({
      mount_checks: [
        {
          id: 'm1',
          name: '本地挂载 1',
          enabled: true,
          sign_file: '/mnt/gd/.ok',
          sign_file_url: '',
        },
      ],
    });

    const { container, rerender } = render(
      <main>
        <h1>仪表盘</h1>
        <DriveChannelsWidget
          variant="bars"
          drives={drives}
          watchAlerts={[{ drive_id: 'd1', drive_name: '日漫主盘', status: 'expiring_soon' }]}
          onNavigate={onNavigate}
        />
        <PoolHealthWidget
          variant="summary"
          accounts={[]}
          pools={[
            {
              id: 'p1',
              name: '主力号池',
              description: '',
              account_ids: ['a1', 'a2'],
              strategy: 'least_inflight',
              max_concurrency: 6,
              cooldown_base_secs: 60,
              created_at: '2026-01-01T00:00:00Z',
            },
          ]}
          accountHealth={[
            {
              account_id: 'a1',
              status: 'healthy',
              inflight: 1,
              total_requests: 100,
              total_errors: 0,
              avg_latency_ms: 120,
              consecutive_failures: 0,
              cooldown_remaining_secs: 0,
              denied_drives: [],
            },
            {
              account_id: 'a2',
              status: 'cooling',
              inflight: 0,
              total_requests: 50,
              total_errors: 2,
              avg_latency_ms: 200,
              consecutive_failures: 1,
              cooldown_remaining_secs: 30,
              denied_drives: [],
            },
          ]}
          onNavigate={onNavigate}
        />
        <SyncBatchesWidget
          variant="pulse"
          recentHistory={sampleBatchHistory}
          todayCompleted={6}
          historyCompleted={42}
          onNavigate={onNavigate}
        />
        <MountProbeWidget
          variant="list"
          config={config}
          failedMounts={[]}
          onNavigate={onNavigate}
        />
        <QuickActionsWidget
          variant="grid"
          pendingApprovals={2}
          onOpenApprovalsModal={onOpenApprovalsModal}
          onNavigate={onNavigate}
        />
      </main>
    );

    expect(screen.getByText('日漫主盘')).toBeInTheDocument();
    expect(screen.getByText('50%')).toBeInTheDocument();
    expect(screen.getByText('本地挂载 1')).toBeInTheDocument();

    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: /全盘增量同步/ }));
    });
    expect(syncSpy).toHaveBeenCalledTimes(1);

    fireEvent.click(screen.getByRole('button', { name: /待办审批 \(2\)/ }));
    expect(onOpenApprovalsModal).toHaveBeenCalledTimes(1);

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    rerender(
      <main>
        <h1>仪表盘</h1>
        <DriveChannelsWidget
          variant="chips"
          drives={drives}
          watchAlerts={[{ drive_id: 'd1', drive_name: '日漫主盘', status: 'expired' }]}
          onNavigate={onNavigate}
        />
        <PoolHealthWidget
          variant="breakdown"
          accounts={[]}
          pools={[
            {
              id: 'p1',
              name: '主力号池',
              description: '',
              account_ids: ['a1'],
              strategy: 'round_robin',
              max_concurrency: 4,
              cooldown_base_secs: 60,
              created_at: '2026-01-01T00:00:00Z',
            },
          ]}
          accountHealth={[
            {
              account_id: 'a1',
              status: 'healthy',
              inflight: 0,
              total_requests: 10,
              total_errors: 0,
              avg_latency_ms: 80,
              consecutive_failures: 0,
              cooldown_remaining_secs: 0,
              denied_drives: [],
            },
          ]}
          onNavigate={onNavigate}
        />
        <SyncBatchesWidget
          variant="list"
          recentHistory={sampleBatchHistory}
          todayCompleted={2}
          historyCompleted={10}
          onNavigate={onNavigate}
        />
        <MountProbeWidget
          variant="grid"
          config={config}
          failedMounts={[
            {
              rule_id: 'm1',
              rule_name: '本地挂载 1',
              healthy: false,
              error: '哨兵文件缺失',
              checked_at: '2026-06-01T10:00:00Z',
            },
          ]}
          onNavigate={onNavigate}
        />
        <QuickActionsWidget variant="inline" pendingApprovals={0} onNavigate={onNavigate} />
      </main>
    );

    expect(screen.getByText('主力号池')).toBeInTheDocument();
    expect(screen.getByText('Anime Sync')).toBeInTheDocument();
    expect(screen.getByText('哨兵文件缺失')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: '实时系统日志' }));
    expect(onNavigate).toHaveBeenCalledWith('logs');

    rerender(
      <main>
        <h1>仪表盘</h1>
        <DriveChannelsWidget variant="bars" drives={[]} watchAlerts={[]} onNavigate={onNavigate} />
        <PoolHealthWidget
          variant="summary"
          accounts={[]}
          pools={[]}
          accountHealth={[]}
          onNavigate={onNavigate}
        />
        <SyncBatchesWidget
          variant="list"
          recentHistory={[]}
          todayCompleted={0}
          historyCompleted={0}
          onNavigate={onNavigate}
        />
        <MountProbeWidget
          variant="list"
          config={makeConfig({ mount_checks: [] })}
          failedMounts={[]}
          onNavigate={onNavigate}
        />
      </main>
    );
    expect(screen.getByText('暂未接入云盘')).toBeInTheDocument();
    expect(screen.getByText('暂无已授权账号')).toBeInTheDocument();
    expect(screen.getByText('暂无同步执行历史')).toBeInTheDocument();
    expect(screen.getByText('未配置本地挂载探测规则')).toBeInTheDocument();
  });
});
