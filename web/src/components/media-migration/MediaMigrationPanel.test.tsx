import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { MediaMigrationPanel, PosterWallCard } from './index';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import { tasksApi } from '../../api/tasks';
import type { MediaCatalogCard, MediaCatalogEntryDetail } from '../../types/mediaCatalog';

vi.mock('../../stores/toastStore', () => ({
  notify: vi.fn(),
}));

const MOCK_TASKS = [
  { id: 't-air', name: '追新动漫' },
  { id: 't-done', name: '完结动漫' },
] as never[];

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
          version_key: 'LoliHouse · 1080p',
          release_group: 'LoliHouse',
          quality: '1080p',
          language: '简繁',
          present_count: 12,
          expected_count: 12,
          aired_count: 12,
          complete: true,
          latest_modified_at: 1700000000,
          cells: [
            {
              episode: 1,
              state: 'present',
              file_name: 'S01E01.mkv',
              file_size: 1_000_000_000,
              air_date: '2026-01-01',
              ep_title: '第1集',
            },
          ],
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
    vi.spyOn(tasksApi, 'listTasks').mockResolvedValue(MOCK_TASKS);
    vi.spyOn(mediaCatalogApi, 'listEntries').mockResolvedValue({
      task_id: 't-air',
      task_name: '追新动漫',
      drive_id: 'drv1',
      has_tmdb_key: true,
      tmdb_source: 'global',
      bangumi_enabled: true,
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
});
