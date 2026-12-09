import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { DashboardPanel } from './DashboardPanel';
import { installFetchRouter, makeConfig, makeOverview } from '../test/fixtures';

describe('DashboardPanel accessibility', () => {
  it('renders Emby media wall links with accessible focus-visible ring styles instead of focus:outline-none', async () => {
    installFetchRouter({
      'GET /api/dashboard/media': () => ({
        emby_connected: true,
        emby_summaries: [
          {
            server_id: 'emby-1',
            server_name: 'Main Emby',
            online: true,
            movie_count: 12,
            series_count: 4,
            episode_count: 48,
            libraries: [
              { id: 'lib-1', name: 'Movies', collection_type: 'movies', item_count: 12 },
            ],
          },
        ],
        latest_items: [
          {
            server_id: 'emby-1',
            server_name: 'Main Emby',
            item_id: 'item-1',
            name: 'Interstellar',
            item_type: 'Movie',
            year: 2014,
            library_name: 'Movies',
            poster_url: '',
            emby_web_url: 'https://emby.example.com/item/1',
            rating: 8.7,
          },
        ],
        recent_added: [],
        recent_deleted: [],
        today_added_count: 0,
        today_deleted_count: 0,
      }),
    });

    render(
      <DashboardPanel
        overview={makeOverview()}
        config={makeConfig()}
        drives={[]}
        tasks={[]}
        onNavigate={vi.fn()}
        onRefreshAll={vi.fn(async () => {})}
        notify={vi.fn()}
      />
    );

    const mediaLink = await screen.findByRole('link', { name: /Interstellar/ });
    expect(mediaLink).toHaveClass(
      'rounded-lg',
      'focus-visible:outline-none',
      'focus-visible:ring-2',
      'focus-visible:ring-blue-500',
      'focus-visible:ring-offset-2',
      'dark:focus-visible:ring-offset-zinc-900'
    );
    expect(mediaLink).not.toHaveClass('focus:outline-none');
  });
});
