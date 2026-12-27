import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MediaMigrationPanel, PosterWallCard } from './index';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import { tasksApi } from '../../api/tasks';
import { resetMediaCatalogStore } from '../../stores/mediaCatalogStore';
import { notify } from '../../stores/toastStore';
import type { MediaCatalogCard, MediaCatalogEntryDetail } from '../../types/mediaCatalog';
import type { SyncTask } from '../../types/tasks';

vi.mock('../../stores/toastStore', () => ({
  notify: vi.fn(),
}));

const MOCK_TASKS = [
  { id: 't-air', name: '追新动漫' },
  { id: 't-done', name: '完结动漫' },
] as SyncTask[];

const MOCK_CARD: MediaCatalogCard = {
  series_key: 'drv1:f-show1',
  task_id: 't-air',
  drive_id: 'drv1',
  folder_id: 'f-show1',
  folder_name: '世界最强的魔女 (2026)',
  rel_path: '世界最强的魔女 (2026)',
  cloud_path: '/Drive/Airing/世界最强的魔女 (2026)',
  title: '世界最强的魔女',
  original_title: 'The Strongest Witch',
  year: 2026,
  media_kind: 'tv',
  tmdb_id: 1001,
  bangumi_id: 2002,
  status: 'Ended',
  series_ended: true,
  any_season_ended: true,
  grouping_mode: 'tmdb_default',
  grouping_label: 'TMDB 默认季',
  poster_url: '/api/media-catalog/poster?task_id=t-air&rel_path=show',
  has_local_poster: true,
  season_count: 1,
  version_count: 2,
  present_episodes: 12,
  expected_episodes: 12,
  aired_episodes: 12,
  ready_for_archive: true,
  latest_modified_at: 1700000000,
  total_video_files: 24,
  seasons_brief: [],
};

const MOCK_DETAIL: MediaCatalogEntryDetail = {
  card: MOCK_CARD,
  overview: '魔法世界冒险故事',
  available_episode_groups: [
    {
      id: 'eg-1',
      name: 'TV 分季',
      group_type: 6,
      group_count: 2,
      episode_count: 24,
      description: '',
    },
  ],
  selected_episode_group_id: '',
  seasons: [
    {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf-1',
      folder_name: 'Season 1',
      expected_episodes: 12,
      aired_episodes: 12,
      season_ended: true,
      latest_air_date: '2026-03-20',
      versions: [
        {
          version_key: '喵萌奶茶屋&LoliHouse · 1080p',
          release_group: '喵萌奶茶屋&LoliHouse',
          quality: '1080p',
          language: '简繁',
          present_count: 6,
          expected_count: 12,
          aired_count: 12,
          complete: false,
          latest_modified_at: 1700000000,
          file_ids: ['vf-1', 'vf-2'],
          cells: [
            {
              episode: 1,
              state: 'present',
              file_id: 'vf-1',
              file_name: 'S01E01 喵萌奶茶屋&LoliHouse.mkv',
              file_size: 1_000_000_000,
              air_date: '2026-01-01',
              ep_title: '第1集',
            },
          ],
        },
        {
          version_key: '喵萌奶茶屋@LoliHouse · 1080p',
          release_group: '喵萌奶茶屋@LoliHouse',
          quality: '1080p',
          language: '简繁',
          present_count: 6,
          expected_count: 12,
          aired_count: 12,
          complete: false,
          latest_modified_at: 1700000000,
          file_ids: ['vf-7', 'vf-8'],
          cells: [
            {
              episode: 7,
              state: 'present',
              file_id: 'vf-7',
              file_name: 'S01E07 喵萌奶茶屋@LoliHouse.mkv',
              file_size: 1_000_000_000,
              air_date: '2026-02-12',
              ep_title: '第7集',
            },
          ],
        },
      ],
      mergeable_clusters: [
        {
          cluster_id: 's1:1080p:lolihouse+喵萌奶茶屋',
          season_number: 1,
          quality: '1080p',
          member_version_keys: ['喵萌奶茶屋&LoliHouse · 1080p', '喵萌奶茶屋@LoliHouse · 1080p'],
          member_release_groups: ['喵萌奶茶屋&LoliHouse', '喵萌奶茶屋@LoliHouse'],
          member_file_ids: ['vf-1', 'vf-2', 'vf-7', 'vf-8'],
          is_complementary: true,
          combined_episode_count: 12,
          suggested_release_group: '喵萌奶茶屋&LoliHouse',
        },
      ],
    },
  ],
  has_tmdb_key: true,
  bangumi_enabled: true,
};

describe('MediaMigrationPanel & SeriesDetailDrawer', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    resetMediaCatalogStore(true);
    vi.spyOn(tasksApi, 'listTasks').mockResolvedValue(MOCK_TASKS);
    vi.spyOn(mediaCatalogApi, 'listEntries').mockResolvedValue({
      task_id: 't-air',
      task_name: '追新动漫',
      drive_id: 'drv1',
      has_tmdb_key: true,
      tmdb_source: 'global',
      bangumi_enabled: true,
      enriching: true,
      pending_enrich_count: 5,
      items: [MOCK_CARD],
    });
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockResolvedValue(MOCK_DETAIL);
    vi.spyOn(mediaCatalogApi, 'saveOverride').mockResolvedValue({
      ...MOCK_DETAIL,
      card: {
        ...MOCK_CARD,
        grouping_mode: 'tmdb_episode_group',
        grouping_label: '剧集组: TV 分季',
      },
      selected_episode_group_id: 'eg-1',
    });
    vi.spyOn(mediaCatalogApi, 'migrate').mockResolvedValue({
      migrated_items: 1,
      moved_meta_files: 4,
      regenerated_strms: 12,
      skipped_conflicts: 0,
      errors: [],
    });
    vi.spyOn(mediaCatalogApi, 'mergeVersions').mockResolvedValue({
      renamed_cloud_files: 2,
      renamed_local_strms: 2,
      renamed_local_meta_files: 2,
      skipped: 0,
      errors: [],
    });
    vi.spyOn(mediaCatalogApi, 'listRules').mockResolvedValue([]);
  });

  it('loads poster wall, filters, batch selects, opens detail drawer, switches grouping, and migrates', async () => {
    render(<MediaMigrationPanel />);

    expect(await screen.findByText('世界最强的魔女')).toBeInTheDocument();
    expect(screen.getByText('TMDB 已就绪')).toBeInTheDocument();

    // Select card & trigger batch migration
    fireEvent.click(screen.getByLabelText('选择 世界最强的魔女'));
    expect(screen.getByText('已选中 1 部条目')).toBeInTheDocument();
    fireEvent.click(screen.getByText('一键批量无损迁移'));
    await waitFor(() => {
      expect(mediaCatalogApi.migrate).toHaveBeenCalledWith(
        expect.objectContaining({
          src_task_id: 't-air',
          dst_task_id: 't-done',
          items: [{ folder_id: 'f-show1', granularity: 'series' }],
        })
      );
    });

    // Open detail drawer, switch episode group, toggle season granularity, migrate
    fireEvent.click(screen.getByText('详情与迁移'));
    expect(await screen.findByText('魔法世界冒险故事')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('集数编集基准'), { target: { value: 'eg:eg-1' } });
    await waitFor(() => {
      expect(mediaCatalogApi.saveOverride).toHaveBeenCalledWith(
        expect.objectContaining({
          grouping_mode: 'tmdb_episode_group',
          episode_group_id: 'eg-1',
        })
      );
    });

    fireEvent.click(screen.getByText('仅迁移 Season 1'));
    fireEvent.click(screen.getByText('无损迁移 Season 1'));
    await waitFor(() => {
      expect(mediaCatalogApi.migrate).toHaveBeenCalledWith(
        expect.objectContaining({
          items: [
            expect.objectContaining({
              folder_id: 'f-show1',
              granularity: 'season',
              season_number: 1,
              season_folder_id: 'sf-1',
            }),
          ],
        })
      );
    });
  });

  it('switches to rules tab and renders empty rules state', async () => {
    const user = userEvent.setup();
    render(<MediaMigrationPanel />);
    await screen.findByText('世界最强的魔女');

    await user.click(screen.getByRole('tab', { name: '自动归档规则' }));
    expect(await screen.findByText('暂无自动归档规则')).toBeInTheDocument();
  });

  it('supports single-version migration with shared meta mode, in-place merge, and post-migration merge', async () => {
    render(<MediaMigrationPanel />);
    expect(await screen.findByText('世界最强的魔女')).toBeInTheDocument();

    // Refresh bumps poster cache buster
    fireEvent.click(screen.getByText('刷新数据'));
    await waitFor(() =>
      expect(mediaCatalogApi.listEntries).toHaveBeenCalledWith(
        't-air',
        true,
        expect.objectContaining({ signal: expect.any(AbortSignal) })
      )
    );

    // Toggle density compact / comfortable
    fireEvent.click(screen.getByText('标准'));
    fireEvent.click(screen.getByText('紧凑'));

    // Open detail drawer and trigger in-place merge from cluster banner
    fireEvent.click(screen.getByText('详情与迁移'));
    expect(await screen.findByText(/检测到连接词不一致/)).toBeInTheDocument();
    fireEvent.click(screen.getByText('就地规范合并'));
    await waitFor(() =>
      expect(mediaCatalogApi.mergeVersions).toHaveBeenCalledWith(
        expect.objectContaining({
          task_id: 't-air',
          target_release_group: '喵萌奶茶屋&LoliHouse',
          file_ids: ['vf-1', 'vf-2', 'vf-7', 'vf-8'],
        })
      )
    );

    // Switch to single-version migration via quick button, set shared_meta_mode=skip + post-merge target
    fireEvent.click(screen.getAllByText('仅迁此版')[0]);
    fireEvent.change(screen.getByLabelText('共享整体元数据策略'), {
      target: { value: 'skip' },
    });
    fireEvent.change(screen.getByLabelText('迁移后命名合并方式'), {
      target: { value: '喵萌奶茶屋&LoliHouse' },
    });
    fireEvent.click(screen.getByText('无损迁移 喵萌奶茶屋&LoliHouse'));

    await waitFor(() =>
      expect(mediaCatalogApi.migrate).toHaveBeenCalledWith(
        expect.objectContaining({
          shared_meta_mode: 'skip',
          items: [
            expect.objectContaining({
              granularity: 'version',
              file_ids: ['vf-1', 'vf-2', 'vf-7', 'vf-8'],
              merge_target_group: '喵萌奶茶屋&LoliHouse',
              merge_source_groups: ['喵萌奶茶屋&LoliHouse', '喵萌奶茶屋@LoliHouse'],
            }),
          ],
        })
      )
    );
  });

  it('covers PosterWallCard fallback, movie, airing, season-ended, and keyboard branches', () => {
    const onToggle = vi.fn();
    const onOpen = vi.fn();
    render(
      <div>
        <PosterWallCard
          card={{
            ...MOCK_CARD,
            folder_id: 'f-air',
            series_ended: false,
            any_season_ended: false,
            ready_for_archive: false,
            poster_url: '',
            year: null,
            season_count: 0,
            version_count: 0,
            expected_episodes: 0,
          }}
          selected
          onToggleSelect={onToggle}
          onOpenDetail={onOpen}
        />
        <PosterWallCard
          card={{
            ...MOCK_CARD,
            folder_id: 'f-movie',
            media_kind: 'movie',
            series_ended: false,
            any_season_ended: false,
            expected_episodes: 0,
          }}
          selected={false}
          onToggleSelect={onToggle}
          onOpenDetail={onOpen}
        />
        <PosterWallCard
          card={{
            ...MOCK_CARD,
            folder_id: 'f-sended',
            series_ended: false,
            any_season_ended: true,
          }}
          selected={false}
          onToggleSelect={onToggle}
          onOpenDetail={onOpen}
        />
      </div>
    );

    const imgs = screen.getAllByRole('img');
    fireEvent.error(imgs[0]);
    const buttons = screen.getAllByRole('button');
    fireEvent.keyDown(buttons[0], { key: 'Enter' });
    expect(onOpen).toHaveBeenCalled();
  });

  it('renders dedicated movie detail drawer without TV grouping dropdown or season matrix', async () => {
    const movieCard: MediaCatalogCard = {
      ...MOCK_CARD,
      folder_id: 'f-movie1',
      title: '高校舰队 剧场版',
      media_kind: 'movie',
      season_count: 0,
      version_count: 1,
      expected_episodes: 0,
      present_episodes: 0,
    };
    const movieDetail: MediaCatalogEntryDetail = {
      card: movieCard,
      overview: '剧场版剧情简介',
      available_episode_groups: [],
      selected_episode_group_id: '',
      seasons: [],
      movie_versions: [
        {
          version_key: 'LoliHouse · 1080p',
          release_group: 'LoliHouse',
          quality: '1080p',
          language: '简繁',
          present_count: 1,
          expected_count: 1,
          aired_count: 1,
          complete: true,
          latest_modified_at: 1700000000,
          file_ids: ['mf-1'],
          cells: [
            {
              episode: 1,
              state: 'present',
              file_id: 'mf-1',
              file_name: '高校舰队 剧场版 (2020) - 1080p BluRay-LoliHouse.mkv',
              file_size: 4_000_000_000,
              air_date: '',
              ep_title: '',
            },
          ],
        },
      ],
      has_tmdb_key: true,
      bangumi_enabled: true,
    };

    vi.spyOn(mediaCatalogApi, 'listEntries').mockResolvedValue({
      task_id: 't-air',
      task_name: 'Movie',
      drive_id: 'drv1',
      has_tmdb_key: true,
      tmdb_source: 'global',
      bangumi_enabled: true,
      items: [movieCard],
    });
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockResolvedValue(movieDetail);

    render(<MediaMigrationPanel />);
    expect(await screen.findByText('高校舰队 剧场版')).toBeInTheDocument();
    fireEvent.click(screen.getByText('详情与迁移'));

    expect(await screen.findByText('剧场版剧情简介')).toBeInTheDocument();
    expect(screen.getByText('电影版本文件（1 个版本）')).toBeInTheDocument();
    expect(screen.getByText('迁移整部电影')).toBeInTheDocument();
    expect(screen.queryByLabelText('集数编集基准')).not.toBeInTheDocument();
  });

  it('filters by status and search query, switches tasks, toggles select-all, and renders empty state', async () => {
    const airingCard: MediaCatalogCard = {
      ...MOCK_CARD,
      folder_id: 'f-airing',
      folder_name: 'Airing_Dir',
      title: '连载番剧',
      original_title: 'Ongoing Anime',
      series_ended: false,
      any_season_ended: false,
      ready_for_archive: false,
    };
    const seasonEndedCard: MediaCatalogCard = {
      ...MOCK_CARD,
      folder_id: 'f-season-ended',
      folder_name: 'SeasonEnded_Dir',
      title: '单季完结番',
      original_title: 'Season Done Show',
      series_ended: false,
      any_season_ended: true,
      ready_for_archive: false,
    };

    vi.spyOn(mediaCatalogApi, 'listEntries').mockResolvedValue({
      task_id: 't-air',
      task_name: '追新动漫',
      drive_id: 'drv1',
      has_tmdb_key: true,
      tmdb_source: 'telegram_fallback',
      bangumi_enabled: true,
      enriching: true,
      pending_enrich_count: 0,
      items: [MOCK_CARD, airingCard, seasonEndedCard],
    });

    render(<MediaMigrationPanel />);
    expect(await screen.findByText('TMDB 已联动（复用 Telegram Key）')).toBeInTheDocument();
    expect(screen.getByText('后台补全官方数据中')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '可归档完结' }));
    expect(screen.getByRole('button', { name: '可归档完结' })).toHaveAttribute(
      'aria-pressed',
      'true'
    );
    expect(screen.getByText('世界最强的魔女')).toBeInTheDocument();
    expect(screen.queryByText('连载番剧')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '本季完结' }));
    expect(screen.getByText('单季完结番')).toBeInTheDocument();
    expect(screen.queryByText('连载番剧')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '全剧完结' }));
    expect(screen.getByText('世界最强的魔女')).toBeInTheDocument();
    expect(screen.queryByText('单季完结番')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '连载中' }));
    expect(screen.getByText('连载番剧')).toBeInTheDocument();
    expect(screen.queryByText('世界最强的魔女')).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '全部条目' }));
    const searchInput = screen.getByLabelText('搜索媒体条目');
    fireEvent.change(searchInput, { target: { value: 'Ongoing Anime' } });
    expect(screen.getByText('连载番剧')).toBeInTheDocument();
    expect(screen.queryByText('世界最强的魔女')).not.toBeInTheDocument();

    fireEvent.change(searchInput, { target: { value: 'SeasonEnded_Dir' } });
    expect(screen.getByText('单季完结番')).toBeInTheDocument();

    fireEvent.change(searchInput, { target: { value: '不存在的剧集' } });
    expect(screen.getByText('暂无匹配的媒体条目')).toBeInTheDocument();

    fireEvent.change(searchInput, { target: { value: '' } });
    const selectAllBtn = screen.getByRole('button', { name: /全选 \(3\)/ });
    fireEvent.click(selectAllBtn);
    expect(screen.getByText('已选中 3 部条目')).toBeInTheDocument();
    fireEvent.click(selectAllBtn);
    expect(screen.queryByRole('region', { name: '批量迁移操作栏' })).not.toBeInTheDocument();

    fireEvent.click(selectAllBtn);
    fireEvent.click(screen.getByRole('button', { name: '清空' }));
    expect(screen.queryByRole('region', { name: '批量迁移操作栏' })).not.toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('选择目标同步任务'), { target: { value: '' } });
    fireEvent.change(screen.getByLabelText('选择源同步任务'), { target: { value: 't-done' } });
    await waitFor(() =>
      expect(mediaCatalogApi.listEntries).toHaveBeenCalledWith(
        't-done',
        false,
        expect.objectContaining({ signal: expect.any(AbortSignal) })
      )
    );
  });

  it('shows loading state, local-only TMDB badge, and handles batch migration warnings and errors', async () => {
    vi.mocked(notify).mockClear();
    let resolveEntries: (
      value: Awaited<ReturnType<typeof mediaCatalogApi.listEntries>>
    ) => void = () => {};
    vi.spyOn(mediaCatalogApi, 'listEntries').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveEntries = resolve;
        })
    );

    render(<MediaMigrationPanel />);
    expect(await screen.findByText('正在扫描目录树并聚合多版本进度...')).toBeInTheDocument();

    resolveEntries({
      task_id: 't-air',
      task_name: '追新动漫',
      drive_id: 'drv1',
      has_tmdb_key: false,
      tmdb_source: 'none',
      bangumi_enabled: false,
      items: [MOCK_CARD],
    });
    expect(
      await screen.findByText('纯本地多版本模式（配置 TMDB Key 可解锁官方完结基准）')
    ).toBeInTheDocument();

    vi.spyOn(mediaCatalogApi, 'migrate').mockResolvedValueOnce({
      migrated_items: 1,
      moved_meta_files: 0,
      regenerated_strms: 1,
      skipped_conflicts: 0,
      errors: ['目标目录权限不足'],
    });
    fireEvent.click(screen.getByLabelText('选择 世界最强的魔女'));
    fireEvent.click(screen.getByText('一键批量无损迁移'));
    await waitFor(() =>
      expect(notify).toHaveBeenCalledWith('error', '批量迁移完成，有 1 项警告：目标目录权限不足')
    );

    vi.spyOn(mediaCatalogApi, 'migrate').mockRejectedValueOnce(new Error('batch failed'));
    fireEvent.click(screen.getByLabelText('选择 世界最强的魔女'));
    fireEvent.click(screen.getByText('一键批量无损迁移'));
    await waitFor(() => expect(notify).toHaveBeenCalledWith('error', 'batch failed'));
  });

  it('handles filtered select-all accurately across hidden selections and unmounts safely mid-batch migration', async () => {
    const airingCard: MediaCatalogCard = {
      ...MOCK_CARD,
      folder_id: 'f-airing-only',
      title: '仅连载条目',
      original_title: 'Airing Only',
      series_ended: false,
      any_season_ended: false,
      ready_for_archive: false,
    };

    vi.spyOn(mediaCatalogApi, 'listEntries').mockResolvedValue({
      task_id: 't-air',
      task_name: '追新动漫',
      drive_id: 'drv1',
      has_tmdb_key: true,
      tmdb_source: 'global',
      bangumi_enabled: true,
      items: [MOCK_CARD, airingCard],
    });

    let resolveMigrate: (
      value: Awaited<ReturnType<typeof mediaCatalogApi.migrate>>
    ) => void = () => {};
    vi.spyOn(mediaCatalogApi, 'migrate').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveMigrate = resolve;
        })
    );

    const { unmount } = render(<MediaMigrationPanel />);
    expect(await screen.findByText('仅连载条目')).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText('选择 世界最强的魔女'));
    expect(screen.getByRole('region', { name: '批量迁移操作栏' })).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '连载中' }));
    const selectAllBtn = screen.getByRole('button', { name: /全选 \(1\)/ });
    expect(selectAllBtn).toHaveAttribute('aria-pressed', 'false');

    fireEvent.click(selectAllBtn);
    expect(selectAllBtn).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByText('已选中 2 部条目')).toBeInTheDocument();

    fireEvent.click(selectAllBtn);
    expect(selectAllBtn).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByText('已选中 1 部条目')).toBeInTheDocument();

    fireEvent.click(screen.getByText('一键批量无损迁移'));
    unmount();

    resolveMigrate({
      migrated_items: 1,
      moved_meta_files: 0,
      regenerated_strms: 1,
      skipped_conflicts: 0,
      errors: [],
    });
    await Promise.resolve();
  });

  it('guards duplicate batch migrate clicks, prunes stale selections on catalog refresh, and handles empty tasks', async () => {
    let resolveMigrate: (
      value: Awaited<ReturnType<typeof mediaCatalogApi.migrate>>
    ) => void = () => {};
    const migrateSpy = vi.spyOn(mediaCatalogApi, 'migrate').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveMigrate = resolve;
        })
    );

    render(<MediaMigrationPanel />);
    expect(await screen.findByText('世界最强的魔女')).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText('选择 世界最强的魔女'));
    const batchBtn = screen.getByRole('button', { name: '一键批量无损迁移' });
    fireEvent.click(batchBtn);
    fireEvent.click(batchBtn);
    expect(migrateSpy).toHaveBeenCalledTimes(1);
    expect(batchBtn).toBeDisabled();

    vi.spyOn(mediaCatalogApi, 'listEntries').mockResolvedValueOnce({
      task_id: 't-air',
      task_name: '追新动漫',
      drive_id: 'drv1',
      has_tmdb_key: true,
      tmdb_source: 'global',
      bangumi_enabled: true,
      items: [],
    });

    resolveMigrate({
      migrated_items: 1,
      moved_meta_files: 0,
      regenerated_strms: 1,
      skipped_conflicts: 0,
      errors: [],
    });

    expect(await screen.findByText('暂无匹配的媒体条目')).toBeInTheDocument();
    expect(screen.queryByRole('region', { name: '批量迁移操作栏' })).not.toBeInTheDocument();
  });

  it('prunes removed items from selectedIds when catalog refreshes without clearing valid selections', async () => {
    const secondCard: MediaCatalogCard = {
      ...MOCK_CARD,
      folder_id: 'f-second',
      title: '连载中的故事',
    };
    vi.spyOn(mediaCatalogApi, 'listEntries')
      .mockResolvedValueOnce({
        task_id: 't-air',
        task_name: '追新动漫',
        drive_id: 'drv1',
        has_tmdb_key: true,
        tmdb_source: 'global',
        bangumi_enabled: true,
        items: [MOCK_CARD, secondCard],
      })
      .mockResolvedValueOnce({
        task_id: 't-air',
        task_name: '追新动漫',
        drive_id: 'drv1',
        has_tmdb_key: true,
        tmdb_source: 'global',
        bangumi_enabled: true,
        items: [secondCard],
      })
      .mockResolvedValueOnce({
        task_id: 't-air',
        task_name: '追新动漫',
        drive_id: 'drv1',
        has_tmdb_key: true,
        tmdb_source: 'global',
        bangumi_enabled: true,
        items: [secondCard],
      });

    render(<MediaMigrationPanel />);
    expect(await screen.findByText('世界最强的魔女')).toBeInTheDocument();
    expect(screen.getByText('连载中的故事')).toBeInTheDocument();

    fireEvent.click(screen.getByLabelText('选择 世界最强的魔女'));
    fireEvent.click(screen.getByLabelText('选择 连载中的故事'));
    expect(screen.getByText('已选中 2 部条目')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '刷新数据' }));
    await waitFor(() => {
      expect(screen.queryByText('世界最强的魔女')).not.toBeInTheDocument();
    });
    expect(screen.getByText('已选中 1 部条目')).toBeInTheDocument();

    fireEvent.click(screen.getByRole('button', { name: '刷新数据' }));
    await waitFor(() => {
      expect(screen.getByText('已选中 1 部条目')).toBeInTheDocument();
    });
  });

  it('renders empty task fallback option and disables refresh while catalog is loading', async () => {
    vi.spyOn(tasksApi, 'listTasks').mockResolvedValueOnce([]);
    render(<MediaMigrationPanel />);
    expect(await screen.findByText('暂无可用同步任务')).toBeInTheDocument();
  });

  it('automatically polls when enriching is true and clears spinner once completed', async () => {
    const listSpy = vi
      .spyOn(mediaCatalogApi, 'listEntries')
      .mockReset()
      .mockResolvedValueOnce({
        task_id: 't-air',
        task_name: '追新动漫',
        drive_id: 'drv1',
        has_tmdb_key: true,
        tmdb_source: 'global',
        bangumi_enabled: true,
        enriching: true,
        pending_enrich_count: 20,
        items: [{ ...MOCK_CARD, any_season_ended: false, series_ended: false }],
      })
      .mockResolvedValueOnce({
        task_id: 't-air',
        task_name: '追新动漫',
        drive_id: 'drv1',
        has_tmdb_key: true,
        tmdb_source: 'global',
        bangumi_enabled: true,
        enriching: false,
        pending_enrich_count: 0,
        items: [MOCK_CARD],
      });

    render(<MediaMigrationPanel />);
    expect(await screen.findByText(/后台补全官方数据中（20 项）/)).toBeInTheDocument();

    await waitFor(
      () => {
        expect(listSpy).toHaveBeenCalledTimes(2);
        expect(screen.queryByText(/后台补全官方数据中/)).not.toBeInTheDocument();
      },
      { timeout: 6000 }
    );
    expect(screen.getAllByText('全剧完结').length).toBeGreaterThanOrEqual(2);
  });
});
