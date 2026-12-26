import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { MediaCatalogCard } from '../../types/mediaCatalog';
import { PosterWallCard } from './PosterWallCard';

const BASE_CARD: MediaCatalogCard = {
  series_key: 'drv1:f-1',
  task_id: 't-air',
  drive_id: 'drv1',
  folder_id: 'f-1',
  folder_name: 'Frieren (2023)',
  rel_path: 'Frieren (2023)',
  cloud_path: '/Drive/Anime/Frieren (2023)',
  title: '葬送的芙莉莲',
  original_title: 'Sousou no Frieren',
  year: 2023,
  media_kind: 'tv',
  tmdb_id: 209867,
  bangumi_id: 400602,
  status: 'Ended',
  series_ended: true,
  any_season_ended: true,
  grouping_mode: 'tmdb_default',
  grouping_label: 'TMDB 默认季',
  poster_url: '/api/media-catalog/poster?task_id=t-air&rel_path=frieren',
  has_local_poster: true,
  season_count: 1,
  version_count: 2,
  present_episodes: 28,
  expected_episodes: 28,
  aired_episodes: 28,
  ready_for_archive: true,
  latest_modified_at: 1700000000,
  total_video_files: 56,
  seasons_brief: [],
};

describe('PosterWallCard', () => {
  it('appends cache-busting parameter with & or ? and recovers after image error on bust change', () => {
    const onToggle = vi.fn();
    const onOpen = vi.fn();
    const { rerender } = render(
      <PosterWallCard
        card={BASE_CARD}
        selected={false}
        posterBust={100}
        onToggleSelect={onToggle}
        onOpenDetail={onOpen}
      />
    );

    const img = screen.getByRole('img', { name: '葬送的芙莉莲' });
    expect(img).toHaveAttribute(
      'src',
      '/api/media-catalog/poster?task_id=t-air&rel_path=frieren&_v=100'
    );

    fireEvent.error(img);
    expect(screen.queryByRole('img', { name: '葬送的芙莉莲' })).not.toBeInTheDocument();

    rerender(
      <PosterWallCard
        card={{ ...BASE_CARD, poster_url: '/static/poster.jpg' }}
        selected={false}
        posterBust={200}
        onToggleSelect={onToggle}
        onOpenDetail={onOpen}
      />
    );

    const recoveredImg = screen.getByRole('img', { name: '葬送的芙莉莲' });
    expect(recoveredImg).toHaveAttribute('src', '/static/poster.jpg?_v=200');
  });

  it('applies content-visibility style only when deferRender is enabled', () => {
    const { container, rerender } = render(
      <PosterWallCard
        card={BASE_CARD}
        selected={false}
        deferRender={true}
        onToggleSelect={vi.fn()}
        onOpenDetail={vi.fn()}
      />
    );

    const root = container.firstElementChild as HTMLElement;
    expect(root.style.contentVisibility).toBe('auto');
    expect(root.style.containIntrinsicSize).toBe('auto 256px');

    rerender(
      <PosterWallCard
        card={BASE_CARD}
        selected={false}
        deferRender={false}
        onToggleSelect={vi.fn()}
        onOpenDetail={vi.fn()}
      />
    );

    expect(root.style.contentVisibility).toBe('');
  });

  it('renders status badges, episode counts, clamped progress, and fallback metadata across media states', () => {
    const { rerender } = render(
      <PosterWallCard
        card={{
          ...BASE_CARD,
          present_episodes: 35,
          expected_episodes: 28,
        }}
        selected={false}
        onToggleSelect={vi.fn()}
        onOpenDetail={vi.fn()}
      />
    );

    expect(screen.getByText('全剧完结')).toBeInTheDocument();
    expect(screen.getByText('2023')).toBeInTheDocument();
    expect(screen.getByText('35/28 集')).toBeInTheDocument();
    expect(screen.getByText('1季·2组')).toBeInTheDocument();

    rerender(
      <PosterWallCard
        card={{
          ...BASE_CARD,
          series_ended: false,
          any_season_ended: true,
          ready_for_archive: false,
          year: null,
          season_count: 0,
          version_count: 0,
          total_video_files: 6,
          present_episodes: 4,
          expected_episodes: 0,
          poster_url: '',
        }}
        selected={true}
        onToggleSelect={vi.fn()}
        onOpenDetail={vi.fn()}
      />
    );

    expect(screen.getByText('有季完结')).toBeInTheDocument();
    expect(screen.getByText('未知年份')).toBeInTheDocument();
    expect(screen.getByText('4/? 集')).toBeInTheDocument();
    expect(screen.getByText('6件')).toBeInTheDocument();

    rerender(
      <PosterWallCard
        card={{
          ...BASE_CARD,
          media_kind: 'movie',
          series_ended: false,
          any_season_ended: false,
          expected_episodes: 0,
        }}
        selected={false}
        onToggleSelect={vi.fn()}
        onOpenDetail={vi.fn()}
      />
    );

    expect(screen.getByText('电影')).toBeInTheDocument();
    expect(screen.queryByText(/集$/)).not.toBeInTheDocument();

    rerender(
      <PosterWallCard
        card={{
          ...BASE_CARD,
          media_kind: 'tv',
          series_ended: false,
          any_season_ended: false,
          ready_for_archive: false,
        }}
        selected={false}
        onToggleSelect={vi.fn()}
        onOpenDetail={vi.fn()}
      />
    );

    expect(screen.getByText('连载中')).toBeInTheDocument();
  });

  it('handles click, Enter/Space keyboard activation, and selection toggle without bubbling', () => {
    const onToggle = vi.fn();
    const onOpen = vi.fn();

    render(
      <PosterWallCard
        card={BASE_CARD}
        selected={false}
        onToggleSelect={onToggle}
        onOpenDetail={onOpen}
      />
    );

    const posterButton = screen.getByRole('button', { name: '查看 葬送的芙莉莲 详情' });
    fireEvent.click(posterButton);
    fireEvent.keyDown(posterButton, { key: 'Enter' });
    fireEvent.keyDown(posterButton, { key: ' ' });
    fireEvent.keyDown(posterButton, { key: 'Escape' });
    expect(onOpen).toHaveBeenCalledTimes(3);

    const selectButton = screen.getByRole('button', { name: '选择 葬送的芙莉莲' });
    expect(selectButton).toHaveAttribute('aria-pressed', 'false');
    fireEvent.click(selectButton);
    expect(onToggle).toHaveBeenCalledWith('f-1');
    expect(onOpen).toHaveBeenCalledTimes(3);

    fireEvent.click(screen.getByRole('button', { name: '详情与迁移' }));
    expect(onOpen).toHaveBeenCalledTimes(4);

    expect(posterButton.contains(selectButton)).toBe(false);
    const progressBar = screen.getByRole('progressbar', { name: '葬送的芙莉莲 入库进度' });
    expect(progressBar).toHaveAttribute('aria-valuenow', '100');
    expect(progressBar).toHaveAttribute('aria-valuemin', '0');
    expect(progressBar).toHaveAttribute('aria-valuemax', '100');
  });

  it('falls back safely for empty titles and malformed NaN or negative episode counts', () => {
    const { rerender } = render(
      <PosterWallCard
        card={{
          ...BASE_CARD,
          title: '   ',
          folder_name: 'Fallback_Folder',
          present_episodes: Number.NaN,
          expected_episodes: -5,
        }}
        selected={false}
        onToggleSelect={vi.fn()}
        onOpenDetail={vi.fn()}
      />
    );

    expect(screen.getByText('Fallback_Folder')).toBeInTheDocument();
    expect(screen.getByText('0/? 集')).toBeInTheDocument();
    expect(screen.getByRole('progressbar', { name: 'Fallback_Folder 入库进度' })).toHaveAttribute(
      'aria-valuenow',
      '0'
    );

    rerender(
      <PosterWallCard
        card={{
          ...BASE_CARD,
          title: '',
          folder_name: '',
          present_episodes: -3,
          expected_episodes: 12,
        }}
        selected={false}
        onToggleSelect={vi.fn()}
        onOpenDetail={vi.fn()}
      />
    );

    expect(screen.getByText('未命名媒体')).toBeInTheDocument();
    expect(screen.getByText('0/12 集')).toBeInTheDocument();
  });
});
