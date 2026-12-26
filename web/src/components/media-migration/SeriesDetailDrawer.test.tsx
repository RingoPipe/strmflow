import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import { resetMediaCatalogStore } from '../../stores/mediaCatalogStore';
import { notify } from '../../stores/toastStore';
import type { MediaCatalogCard, MediaCatalogEntryDetail } from '../../types/mediaCatalog';
import type { SyncTask } from '../../types/tasks';
import { SeriesDetailDrawer } from './SeriesDetailDrawer';
import {
  buildPosterSrc,
  getFooterHint,
  getPrimaryButtonLabel,
  parseGroupingOverride,
  resolveInitialSeason,
  resolveSelectedGroupingValue,
} from './series-detail/seriesDetailUtils';

vi.mock('../../stores/toastStore', () => ({
  notify: vi.fn(),
}));

const TASKS = [
  { id: 't-src', name: '追新动漫' },
  { id: 't-dst', name: '完结动漫' },
] as SyncTask[];

const TV_CARD: MediaCatalogCard = {
  series_key: 'drv1:f-tv',
  task_id: 't-src',
  drive_id: 'drv1',
  folder_id: 'f-tv',
  folder_name: 'Test Show (2026)',
  rel_path: 'Test Show (2026)',
  cloud_path: '/Drive/TV/Test Show (2026)',
  title: '测试剧集',
  original_title: 'Test Show',
  year: 2026,
  media_kind: 'tv',
  tmdb_id: 101,
  bangumi_id: 202,
  status: 'Returning Series',
  series_ended: false,
  any_season_ended: false,
  grouping_mode: 'auto',
  grouping_label: 'TMDB 默认季',
  poster_url: '/api/poster?id=1',
  has_local_poster: true,
  season_count: 2,
  version_count: 2,
  present_episodes: 6,
  expected_episodes: 12,
  aired_episodes: 8,
  ready_for_archive: false,
  latest_modified_at: 1700000000,
  total_video_files: 6,
  seasons_brief: [],
};

const TV_DETAIL: MediaCatalogEntryDetail = {
  card: TV_CARD,
  overview: '剧集简介',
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
      latest_air_date: '2026-03-01',
      versions: [
        {
          version_key: 'GrpA · 1080p',
          release_group: 'GrpA',
          quality: '1080p',
          language: '简繁',
          present_count: 6,
          expected_count: 12,
          aired_count: 12,
          complete: false,
          latest_modified_at: 1700000000,
          file_ids: ['vf-1'],
          cells: [
            {
              episode: 1,
              state: 'present',
              file_id: 'vf-1',
              file_name: 'S01E01.mkv',
              file_size: 1024,
              air_date: '2026-01-01',
              ep_title: 'EP1',
            },
          ],
        },
      ],
      mergeable_clusters: [
        {
          cluster_id: 'c1',
          season_number: 1,
          quality: '1080p',
          member_version_keys: ['GrpA · 1080p', 'GrpB · 1080p'],
          member_release_groups: ['GrpA', 'GrpB'],
          member_file_ids: ['vf-1', 'vf-2'],
          is_complementary: true,
          combined_episode_count: 12,
          suggested_release_group: 'GrpA',
        },
      ],
    },
    {
      season_number: 2,
      season_name: 'Season 2',
      folder_id: 'sf-2',
      folder_name: 'Season 2',
      expected_episodes: 12,
      aired_episodes: 4,
      season_ended: false,
      latest_air_date: '2026-04-01',
      versions: [],
    },
  ],
  has_tmdb_key: true,
  bangumi_enabled: true,
};

const MOVIE_CARD: MediaCatalogCard = {
  ...TV_CARD,
  series_key: 'drv1:f-movie',
  folder_id: 'f-movie',
  title: '测试电影',
  media_kind: 'movie',
  poster_url: '/api/movie-poster',
  season_count: 0,
};

const MOVIE_DETAIL: MediaCatalogEntryDetail = {
  card: MOVIE_CARD,
  overview: '电影简介',
  available_episode_groups: [],
  selected_episode_group_id: '',
  seasons: [],
  movie_versions: [
    {
      version_key: 'MovieGrp1 · 4K',
      release_group: 'MovieGrp1',
      quality: '4K',
      language: '中字',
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
          file_name: 'Movie.4K.mkv',
          file_size: 4096,
          air_date: '',
          ep_title: '',
        },
      ],
    },
    {
      version_key: 'MovieGrp2',
      release_group: 'MovieGrp2',
      quality: '',
      language: '',
      present_count: 1,
      expected_count: 1,
      aired_count: 1,
      complete: true,
      latest_modified_at: 1700000000,
      file_ids: ['mf-2'],
      cells: [],
    },
  ],
  has_tmdb_key: true,
  bangumi_enabled: false,
};

describe('seriesDetailUtils', () => {
  it('resolves initial season, poster url, grouping values, and labels', () => {
    expect(resolveInitialSeason(TV_DETAIL.seasons, 2)).toBe(2);
    expect(resolveInitialSeason(TV_DETAIL.seasons, 99)).toBe(1);
    expect(
      resolveInitialSeason(
        [{ ...TV_DETAIL.seasons[0], season_number: 0, season_name: 'Specials' }],
        5
      )
    ).toBe(0);
    expect(resolveInitialSeason([], 5)).toBe(1);

    expect(buildPosterSrc('', 123)).toBe('');
    expect(buildPosterSrc('/poster.jpg', 0)).toBe('/poster.jpg');
    expect(buildPosterSrc('/poster.jpg', 42)).toBe('/poster.jpg?_v=42');
    expect(buildPosterSrc('/poster?id=1', 42)).toBe('/poster?id=1&_v=42');

    expect(resolveSelectedGroupingValue(null)).toBe('auto');
    expect(resolveSelectedGroupingValue(TV_DETAIL)).toBe('auto');
    expect(
      resolveSelectedGroupingValue({
        ...TV_DETAIL,
        card: { ...TV_CARD, grouping_mode: 'tmdb_default' },
      })
    ).toBe('tmdb_default');
    expect(
      resolveSelectedGroupingValue({
        ...TV_DETAIL,
        card: { ...TV_CARD, grouping_mode: 'bangumi' },
      })
    ).toBe('bangumi');
    expect(
      resolveSelectedGroupingValue({
        ...TV_DETAIL,
        card: { ...TV_CARD, grouping_mode: 'tmdb_episode_group' },
        selected_episode_group_id: 'eg-1',
      })
    ).toBe('eg:eg-1');

    expect(parseGroupingOverride('tmdb_default', TV_DETAIL)).toEqual({
      grouping_mode: 'tmdb_default',
      episode_group_id: '',
      episode_group_name: '',
    });
    expect(parseGroupingOverride('bangumi', TV_DETAIL)).toEqual({
      grouping_mode: 'bangumi',
      episode_group_id: '',
      episode_group_name: '',
    });
    expect(parseGroupingOverride('eg:eg-1', TV_DETAIL)).toEqual({
      grouping_mode: 'tmdb_episode_group',
      episode_group_id: 'eg-1',
      episode_group_name: 'TV 分季',
    });
    expect(parseGroupingOverride('eg:missing-id', TV_DETAIL)).toEqual({
      grouping_mode: 'tmdb_episode_group',
      episode_group_id: 'missing-id',
      episode_group_name: '',
    });
    expect(parseGroupingOverride('auto', TV_DETAIL)).toEqual({
      grouping_mode: 'auto',
      episode_group_id: '',
      episode_group_name: '',
    });

    expect(getFooterHint('series', 'copy', true)).toContain('整部电影迁移');
    expect(getFooterHint('series', 'copy', false)).toContain('整部迁移');
    expect(getFooterHint('season', 'copy', false)).toContain('复制剧集根目录');
    expect(getFooterHint('season', 'skip', false)).toContain('不复制剧集根目录');
    expect(getFooterHint('version', 'copy', false)).toContain('复制共享剧集与季元数据');
    expect(getFooterHint('version', 'skip', false)).toContain('不复制共享整体元数据');

    expect(getPrimaryButtonLabel('series', null, null)).toBe('开始无损迁移');
    expect(getPrimaryButtonLabel('season', null, TV_DETAIL.seasons[0])).toBe('无损迁移 Season 1');
    expect(getPrimaryButtonLabel('version', TV_DETAIL.seasons[0].versions[0], null)).toBe(
      '无损迁移 GrpA'
    );
  });
});

describe('SeriesDetailDrawer', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    resetMediaCatalogStore(true);
  });

  it('supports movie version selection, poster error fallback, refresh, and migration', async () => {
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockResolvedValue(MOVIE_DETAIL);
    const migrateSpy = vi.spyOn(mediaCatalogApi, 'migrate').mockResolvedValue({
      migrated_items: 1,
      moved_meta_files: 1,
      regenerated_strms: 1,
      skipped_conflicts: 0,
      errors: [],
    });
    const onClose = vi.fn();
    const onMigrated = vi.fn();

    render(
      <SeriesDetailDrawer
        open
        card={MOVIE_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        posterBust={100}
        onClose={onClose}
        onMigrated={onMigrated}
      />
    );

    expect(await screen.findByText('Movie.4K.mkv')).toBeInTheDocument();
    expect(screen.getByText('MovieGrp2')).toBeInTheDocument();

    fireEvent.error(screen.getByAltText('测试电影'));
    fireEvent.click(screen.getByText('刷新官方数据'));
    await waitFor(() =>
      expect(mediaCatalogApi.getEntryDetail).toHaveBeenCalledWith(
        't-src',
        'f-movie',
        true,
        expect.any(Object)
      )
    );

    const quickBtns = screen.getAllByText('仅迁此版');
    fireEvent.click(quickBtns[0]);
    fireEvent.click(screen.getByText('无损迁移 MovieGrp1'));

    await waitFor(() => {
      expect(migrateSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          items: [
            expect.objectContaining({
              granularity: 'version',
              version_key: 'MovieGrp1 · 4K',
              file_ids: ['mf-1'],
            }),
          ],
        })
      );
    });
    expect(onMigrated).toHaveBeenCalled();
    expect(onClose).toHaveBeenCalled();
  });

  it('switches seasons, updates migration settings, and handles custom post-merge target and errors', async () => {
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockResolvedValue(TV_DETAIL);
    const migrateSpy = vi.spyOn(mediaCatalogApi, 'migrate').mockResolvedValue({
      migrated_items: 1,
      moved_meta_files: 0,
      regenerated_strms: 1,
      skipped_conflicts: 0,
      errors: ['partial warning'],
    });

    render(
      <SeriesDetailDrawer
        open
        card={TV_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );

    expect(await screen.findByText('剧集简介')).toBeInTheDocument();

    fireEvent.click(screen.getByText('Season 2'));
    expect(screen.getByText(/尚未解析到可识别集号/)).toBeInTheDocument();
    fireEvent.click(screen.getByText('Season 1'));

    fireEvent.click(screen.getByText('仅迁移单一版本'));
    fireEvent.change(screen.getByLabelText('选择迁移版本'), {
      target: { value: 'GrpA · 1080p' },
    });
    fireEvent.change(screen.getByLabelText('迁移后命名合并方式'), {
      target: { value: '__custom__' },
    });
    fireEvent.change(screen.getByLabelText('迁移后自定义制作组名'), {
      target: { value: 'CustomGrp' },
    });
    fireEvent.change(screen.getByLabelText('目标同步任务'), {
      target: { value: 't-dst' },
    });
    fireEvent.change(screen.getByPlaceholderText('如：2026年1月新番'), {
      target: { value: 'Archive' },
    });
    fireEvent.change(screen.getByLabelText('同名元数据冲突策略'), {
      target: { value: 'overwrite' },
    });
    fireEvent.click(screen.getByLabelText('迁移后自动刷新 Emby 源/目标媒体库'));
    fireEvent.click(screen.getByLabelText('同时触发 Rclone / Alist 目录缓存刷新'));
    fireEvent.click(screen.getByText('无损迁移 GrpA'));

    await waitFor(() => {
      expect(migrateSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          dst_subpath: 'Archive',
          conflict_policy: 'overwrite',
          refresh_emby: false,
          refresh_rclone: false,
          items: [
            expect.objectContaining({
              merge_target_group: 'CustomGrp',
              merge_source_groups: ['GrpA', 'GrpB'],
            }),
          ],
        })
      );
    });
    expect(notify).toHaveBeenCalledWith('error', expect.stringContaining('partial warning'));
  });

  it('shows loading state, falls back to airing status, unchecks cluster members, and reports API errors', async () => {
    vi.mocked(notify).mockClear();
    let resolveDetail: (value: MediaCatalogEntryDetail) => void = () => {};
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveDetail = resolve;
        })
    );

    const airingNoStatusDetail: MediaCatalogEntryDetail = {
      ...TV_DETAIL,
      card: {
        ...TV_CARD,
        status: '',
        series_ended: false,
        any_season_ended: false,
      },
      seasons: TV_DETAIL.seasons.map((s) => ({ ...s, season_ended: false })),
    };

    render(
      <SeriesDetailDrawer
        open
        card={TV_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );

    expect(screen.getByText('正在解析多版本分集进度与官方编集信息...')).toBeInTheDocument();
    resolveDetail(airingNoStatusDetail);
    expect(await screen.findByText('连载中')).toBeInTheDocument();

    vi.spyOn(mediaCatalogApi, 'saveOverride').mockRejectedValueOnce(new Error('override failed'));
    fireEvent.change(screen.getByLabelText('集数编集基准'), { target: { value: 'tmdb_default' } });
    await waitFor(() => expect(notify).toHaveBeenCalledWith('error', 'override failed'));

    vi.spyOn(mediaCatalogApi, 'mergeVersions').mockResolvedValueOnce({
      renamed_cloud_files: 1,
      renamed_local_strms: 1,
      renamed_local_meta_files: 0,
      skipped: 0,
      errors: ['merge warn'],
    });
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockResolvedValue(airingNoStatusDetail);
    fireEvent.click(screen.getByText('就地规范合并'));
    await waitFor(() =>
      expect(notify).toHaveBeenCalledWith('error', '合并完成但有 1 项警告：merge warn')
    );

    vi.spyOn(mediaCatalogApi, 'mergeVersions').mockRejectedValueOnce(new Error('merge failed'));
    fireEvent.click(screen.getByText('就地规范合并'));
    await waitFor(() => expect(notify).toHaveBeenCalledWith('error', 'merge failed'));

    fireEvent.click(screen.getByText('仅迁移单一版本'));
    fireEvent.click(screen.getByRole('button', { name: '迁移整部剧集' }));
    expect(screen.getByRole('button', { name: '迁移整部剧集' })).toHaveAttribute(
      'aria-pressed',
      'true'
    );

    fireEvent.click(screen.getByText('仅迁移单一版本'));
    fireEvent.click(screen.getByLabelText(/一并迁移同源互补版本/));
    expect(screen.queryByLabelText('迁移后命名合并方式')).not.toBeInTheDocument();

    const migrateSpy = vi
      .spyOn(mediaCatalogApi, 'migrate')
      .mockRejectedValueOnce(new Error('migrate failed'));
    fireEvent.click(screen.getByText('无损迁移 GrpA'));
    await waitFor(() =>
      expect(migrateSpy).toHaveBeenCalledWith(
        expect.objectContaining({
          items: [
            expect.objectContaining({
              granularity: 'version',
              file_ids: ['vf-1'],
              merge_target_group: '',
              merge_source_groups: [],
            }),
          ],
        })
      )
    );
    expect(notify).toHaveBeenCalledWith('error', 'migrate failed');
  });

  it('handles detail load error, empty version file_ids validation, and no-season fallback', async () => {
    vi.mocked(notify).mockClear();
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockRejectedValueOnce(new Error('detail failed'));

    const { rerender } = render(
      <SeriesDetailDrawer
        open
        card={TV_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );
    await waitFor(() => expect(notify).toHaveBeenCalledWith('error', 'detail failed'));

    const noFilesDetail: MediaCatalogEntryDetail = {
      ...TV_DETAIL,
      card: { ...TV_CARD, folder_id: 'f-no-files' },
      seasons: [
        {
          ...TV_DETAIL.seasons[0],
          mergeable_clusters: [],
          versions: [
            {
              ...TV_DETAIL.seasons[0].versions[0],
              file_ids: undefined,
              cells: [
                {
                  episode: 1,
                  state: 'aired_missing',
                  file_name: '',
                  file_size: 0,
                  air_date: '',
                  ep_title: '',
                },
              ],
            },
          ],
        },
      ],
    };

    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockResolvedValueOnce(noFilesDetail);
    rerender(
      <SeriesDetailDrawer
        open
        card={{ ...TV_CARD, folder_id: 'f-no-files' }}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );

    expect(await screen.findByText('仅迁移单一版本')).toBeInTheDocument();
    fireEvent.click(screen.getByText('仅迁移单一版本'));
    fireEvent.click(screen.getByText('无损迁移 GrpA'));
    expect(notify).toHaveBeenCalledWith('error', '当前所选版本未找到可迁移的视频文件');

    const noSeasonDetail: MediaCatalogEntryDetail = {
      ...TV_DETAIL,
      card: { ...TV_CARD, folder_id: 'f-no-season' },
      seasons: [],
    };
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockResolvedValueOnce(noSeasonDetail);
    rerender(
      <SeriesDetailDrawer
        open
        card={{ ...TV_CARD, folder_id: 'f-no-season' }}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );
    expect(await screen.findByRole('button', { name: '仅迁移 当前季' })).toBeDisabled();
  });

  it('aborts pending detail load on close, clears loading on cached reopen, and drops stale grouping overrides after card switch', async () => {
    vi.mocked(notify).mockClear();
    let capturedSignal: AbortSignal | undefined;
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockImplementationOnce(
      (_taskId, _folderId, _force, opts) => {
        capturedSignal = opts?.signal;
        return new Promise(() => {});
      }
    );

    const { rerender } = render(
      <SeriesDetailDrawer
        open={true}
        card={TV_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );

    expect(screen.getByRole('status')).toHaveTextContent('正在解析多版本分集进度与官方编集信息...');
    expect(capturedSignal?.aborted).toBe(false);

    rerender(
      <SeriesDetailDrawer
        open={false}
        card={TV_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );
    expect(capturedSignal?.aborted).toBe(true);

    let resolveOverride: (value: MediaCatalogEntryDetail) => void = () => {};
    vi.spyOn(mediaCatalogApi, 'getEntryDetail')
      .mockResolvedValueOnce(TV_DETAIL)
      .mockResolvedValueOnce(MOVIE_DETAIL);
    vi.spyOn(mediaCatalogApi, 'saveOverride').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveOverride = resolve;
        })
    );

    rerender(
      <SeriesDetailDrawer
        open={true}
        card={TV_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );

    expect(await screen.findByText('剧集简介')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /TMDB #101/ })).toHaveAttribute(
      'rel',
      'noopener noreferrer'
    );
    expect(screen.getByRole('link', { name: /Bangumi #202/ })).toHaveAttribute(
      'rel',
      'noopener noreferrer'
    );

    fireEvent.change(screen.getByLabelText('集数编集基准'), { target: { value: 'tmdb_default' } });

    rerender(
      <SeriesDetailDrawer
        open={true}
        card={MOVIE_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );

    expect(await screen.findByText('电影简介')).toBeInTheDocument();

    await act(async () => {
      resolveOverride({
        ...TV_DETAIL,
        overview: '过期剧集简介',
        card: { ...TV_CARD, grouping_label: 'TMDB 默认季' },
      });
      await Promise.resolve();
    });

    expect(screen.getByText('电影简介')).toBeInTheDocument();
    expect(screen.queryByText('过期剧集简介')).not.toBeInTheDocument();
  });

  it('shows actionable error recovery panel on detail load failure and retries cleanly', async () => {
    vi.mocked(notify).mockClear();
    const getDetailSpy = vi
      .spyOn(mediaCatalogApi, 'getEntryDetail')
      .mockRejectedValueOnce(new Error('网络超时，无法加载详情'))
      .mockResolvedValueOnce(TV_DETAIL);

    render(
      <SeriesDetailDrawer
        open={true}
        card={TV_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('加载条目详情失败');
    expect(alert).toHaveTextContent('网络超时，无法加载详情');
    expect(screen.getByRole('button', { name: '开始无损迁移' })).toBeDisabled();

    fireEvent.click(screen.getByRole('button', { name: '重新加载' }));
    expect(await screen.findByText('剧集简介')).toBeInTheDocument();
    expect(getDetailSpy).toHaveBeenCalledTimes(2);
  });

  it('validates dstSubpath and custom post-merge release group, and guards duplicate migrate and out-of-order grouping overrides', async () => {
    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockResolvedValue(TV_DETAIL);

    let resolveFirstOverride: (value: MediaCatalogEntryDetail) => void = () => {};
    let resolveSecondOverride: (value: MediaCatalogEntryDetail) => void = () => {};
    vi.spyOn(mediaCatalogApi, 'saveOverride')
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveFirstOverride = resolve;
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSecondOverride = resolve;
          })
      );

    let resolveMigrate: (
      value: Awaited<ReturnType<typeof mediaCatalogApi.migrate>>
    ) => void = () => {};
    const migrateSpy = vi.spyOn(mediaCatalogApi, 'migrate').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveMigrate = resolve;
        })
    );

    render(
      <SeriesDetailDrawer
        open={true}
        card={TV_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );

    expect(await screen.findByText('剧集简介')).toBeInTheDocument();

    const groupingSelect = screen.getByLabelText('集数编集基准');
    fireEvent.change(groupingSelect, { target: { value: 'tmdb_default' } });
    fireEvent.change(groupingSelect, { target: { value: 'bangumi' } });

    await act(async () => {
      resolveSecondOverride({
        ...TV_DETAIL,
        overview: '最新 Bangumi 编集简介',
        card: { ...TV_CARD, grouping_mode: 'bangumi', grouping_label: 'Bangumi' },
      });
      await Promise.resolve();
    });
    expect(await screen.findByText('最新 Bangumi 编集简介')).toBeInTheDocument();

    await act(async () => {
      resolveFirstOverride({
        ...TV_DETAIL,
        overview: '过期 TMDB 编集简介',
        card: { ...TV_CARD, grouping_mode: 'tmdb_default', grouping_label: 'TMDB 默认季' },
      });
      await Promise.resolve();
    });
    expect(screen.getByText('最新 Bangumi 编集简介')).toBeInTheDocument();
    expect(screen.queryByText('过期 TMDB 编集简介')).not.toBeInTheDocument();

    const subpathInput = screen.getByPlaceholderText('如：2026年1月新番');
    fireEvent.change(subpathInput, { target: { value: '../escape' } });
    expect(subpathInput).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('alert')).toHaveTextContent('目标子目录不能包含 . 或 .. 路径段');
    expect(screen.getByRole('button', { name: '开始无损迁移' })).toBeDisabled();

    fireEvent.change(subpathInput, { target: { value: '2026Q1' } });
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();

    fireEvent.click(screen.getByText('仅迁移单一版本'));
    fireEvent.change(screen.getByLabelText('迁移后命名合并方式'), {
      target: { value: '__custom__' },
    });
    const customGroupInput = screen.getByLabelText('迁移后自定义制作组名');
    fireEvent.change(customGroupInput, { target: { value: 'Invalid/Group' } });
    expect(customGroupInput).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('alert')).toHaveTextContent('制作组名称不能包含路径分隔符、. 或 ..');
    expect(screen.getByRole('button', { name: '无损迁移 GrpA' })).toBeDisabled();

    fireEvent.change(customGroupInput, { target: { value: 'ValidGrp' } });
    const migrateBtn = screen.getByRole('button', { name: '无损迁移 GrpA' });
    expect(migrateBtn).not.toBeDisabled();
    fireEvent.click(migrateBtn);
    fireEvent.click(migrateBtn);
    expect(migrateSpy).toHaveBeenCalledTimes(1);

    await act(async () => {
      resolveMigrate({
        migrated_items: 1,
        moved_meta_files: 0,
        regenerated_strms: 1,
        skipped_conflicts: 0,
        errors: [],
      });
      await Promise.resolve();
    });
  });

  it('unlocks grouping select on card switch and drops stale override after close/reopen of the same card', async () => {
    const TV_CARD_2: MediaCatalogCard = {
      ...TV_CARD,
      folder_id: 'f-tv-2',
      title: '测试剧集二',
    };
    const TV_DETAIL_2: MediaCatalogEntryDetail = {
      ...TV_DETAIL,
      card: TV_CARD_2,
      overview: '剧集二简介',
    };

    vi.spyOn(mediaCatalogApi, 'getEntryDetail').mockImplementation(async (_taskId, folderId) =>
      folderId === TV_CARD_2.folder_id ? TV_DETAIL_2 : TV_DETAIL
    );

    let resolveSwitchOverride: (value: MediaCatalogEntryDetail) => void = () => {};
    let resolveReopenOverride: (value: MediaCatalogEntryDetail) => void = () => {};
    vi.spyOn(mediaCatalogApi, 'saveOverride')
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveSwitchOverride = resolve;
          })
      )
      .mockImplementationOnce(
        () =>
          new Promise((resolve) => {
            resolveReopenOverride = resolve;
          })
      );

    const { rerender } = render(
      <SeriesDetailDrawer
        open={true}
        card={TV_CARD}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );

    expect(await screen.findByText('剧集简介')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('集数编集基准'), { target: { value: 'tmdb_default' } });
    expect(screen.getByLabelText('集数编集基准')).toBeDisabled();

    rerender(
      <SeriesDetailDrawer
        open={true}
        card={TV_CARD_2}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );
    expect(await screen.findByText('剧集二简介')).toBeInTheDocument();
    expect(screen.getByLabelText('集数编集基准')).not.toBeDisabled();

    fireEvent.change(screen.getByLabelText('集数编集基准'), { target: { value: 'bangumi' } });
    expect(screen.getByLabelText('集数编集基准')).toBeDisabled();

    rerender(
      <SeriesDetailDrawer
        open={false}
        card={TV_CARD_2}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );
    rerender(
      <SeriesDetailDrawer
        open={true}
        card={TV_CARD_2}
        tasks={TASKS}
        defaultDstTaskId="t-dst"
        onClose={vi.fn()}
        onMigrated={vi.fn()}
      />
    );
    expect(await screen.findByText('剧集二简介')).toBeInTheDocument();
    expect(screen.getByLabelText('集数编集基准')).not.toBeDisabled();

    await act(async () => {
      resolveSwitchOverride({ ...TV_DETAIL, overview: '过期切换覆盖' });
      resolveReopenOverride({ ...TV_DETAIL_2, overview: '过期重开覆盖' });
      await Promise.resolve();
    });
    expect(screen.getByText('剧集二简介')).toBeInTheDocument();
    expect(screen.queryByText('过期重开覆盖')).not.toBeInTheDocument();
  });
});
