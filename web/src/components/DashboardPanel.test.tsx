import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { subscribeUnauthorized } from '../api/client';
import { DashboardPanel } from './DashboardPanel';
import { fetchMock } from '../test/setup';
import {
  installFetchRouter,
  jsonResponse,
  makeConfig,
  makeDrive,
  makeOverview,
  makeTask,
} from '../test/fixtures';

function setVisibilityState(state: 'visible' | 'hidden') {
  Object.defineProperty(document, 'visibilityState', {
    value: state,
    configurable: true,
    writable: true,
  });
  document.dispatchEvent(new Event('visibilitychange'));
}

function makeMediaResp() {
  return {
    emby_summaries: [],
    recent_added: [],
    recent_deleted: [],
    latest_items: [],
    generated_at: '2026-01-01T00:00:00Z',
  };
}

describe('DashboardPanel visibility-aware media polling', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    setVisibilityState('visible');
  });

  afterEach(() => {
    setVisibilityState('visible');
    vi.useRealTimers();
  });

  it('aborts in-flight getDashboardMedia requests on unmount', () => {
    const signals: (AbortSignal | null | undefined)[] = [];
    fetchMock.mockImplementation((_input, init) => {
      signals.push(init?.signal);
      return new Promise<Response>(() => {});
    });

    const { unmount } = render(
      <DashboardPanel
        overview={makeOverview()}
        config={makeConfig()}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        onNavigate={vi.fn()}
        onRefreshAll={vi.fn().mockResolvedValue(undefined)}
        notify={vi.fn()}
      />
    );

    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(signals[0]).toBeInstanceOf(AbortSignal);
    expect(signals[0]?.aborted).toBe(false);

    unmount();

    expect(signals[0]?.aborted).toBe(true);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('aborts in-flight requests on tab hide, skips 30s ticks while hidden, and refreshes on restore', async () => {
    const signals: (AbortSignal | null | undefined)[] = [];
    let callCount = 0;

    fetchMock.mockImplementation((_input, init) => {
      callCount++;
      signals.push(init?.signal);
      if (callCount === 1) {
        return new Promise<Response>(() => {});
      }
      return Promise.resolve(jsonResponse(makeMediaResp()));
    });

    render(
      <DashboardPanel
        overview={makeOverview()}
        config={makeConfig()}
        drives={[makeDrive()]}
        tasks={[makeTask()]}
        onNavigate={vi.fn()}
        onRefreshAll={vi.fn().mockResolvedValue(undefined)}
        notify={vi.fn()}
      />
    );

    expect(fetchMock).toHaveBeenCalledTimes(1);
    expect(signals[0]?.aborted).toBe(false);

    // Tab hides: abort in-flight request and skip 30s ticks
    act(() => {
      setVisibilityState('hidden');
    });
    expect(signals[0]?.aborted).toBe(true);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(90000);
    });
    expect(fetchMock).toHaveBeenCalledTimes(1);

    // Tab becomes visible again: refreshes immediately once
    await act(async () => {
      setVisibilityState('visible');
      await Promise.resolve();
    });
    expect(fetchMock).toHaveBeenCalledTimes(2);

    // Next 30s tick fires normally while visible
    await act(async () => {
      await vi.advanceTimersByTimeAsync(30000);
    });
    expect(fetchMock).toHaveBeenCalledTimes(3);
  });

  it('triggers centralized unauthorized listener on HTTP 401 from getDashboardMedia', async () => {
    const onUnauthorized = vi.fn();
    const unsubscribe = subscribeUnauthorized(onUnauthorized);
    fetchMock.mockResolvedValue(jsonResponse({ error: 'unauthorized' }, 401));

    try {
      render(
        <DashboardPanel
          overview={makeOverview()}
          config={makeConfig()}
          drives={[makeDrive()]}
          tasks={[makeTask()]}
          onNavigate={vi.fn()}
          onRefreshAll={vi.fn().mockResolvedValue(undefined)}
          notify={vi.fn()}
        />
      );

      await act(async () => {
        await Promise.resolve();
        await Promise.resolve();
      });

      expect(onUnauthorized).toHaveBeenCalledTimes(1);
    } finally {
      unsubscribe();
    }
  });
});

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
            libraries: [{ id: 'lib-1', name: 'Movies', collection_type: 'movies', item_count: 12 }],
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

describe('DashboardPanel decomposed sections', () => {
  it('renders KPI cards, library filter, expand/collapse poster wall, activity feeds, and tasks table', async () => {
    const onNavigate = vi.fn();
    const notify = vi.fn();
    const onRefreshAll = vi.fn(async () => {});

    const latestItems = Array.from({ length: 9 }, (_, idx) => ({
      server_id: 'emby-1',
      server_name: 'Main Emby',
      item_id: `item-${idx + 1}`,
      name: idx === 0 ? 'Dune' : `Episode ${idx + 1}`,
      item_type: idx === 0 ? 'Movie' : 'Series',
      year: 2024,
      library_name: idx === 0 ? 'Movies' : 'Anime',
      poster_url: '',
      emby_web_url: `https://emby.example.com/item/${idx + 1}`,
      rating: 8.5,
      child_count: idx === 0 ? 0 : 12,
    }));

    installFetchRouter({
      'GET /api/dashboard/media': () => ({
        emby_connected: true,
        emby_summaries: [
          {
            server_id: 'emby-1',
            server_name: 'Main Emby',
            online: true,
            movie_count: 10,
            series_count: 5,
            episode_count: 120,
            public_host: 'https://emby.example.com',
            libraries: [
              { id: 'lib-1', name: 'Movies', collection_type: 'movies', item_count: 10 },
              { id: 'lib-2', name: 'Anime', collection_type: 'tvshows', item_count: 5 },
            ],
          },
        ],
        latest_items: latestItems,
        recent_added: [
          {
            id: 1,
            action: 'updated',
            media_title: 'Dune',
            file_name: 'Dune.2021.mkv',
            rel_path: '/Movies/Dune.2021.mkv',
            file_size: 1024 * 1024 * 1024,
            task_name: 'Movies Sync',
            created_at: '2026-01-01T12:00:00Z',
            episode_label: '',
            meta_gc_count: 0,
          },
        ],
        recent_deleted: [
          {
            id: 2,
            action: 'spared',
            media_title: 'Old Show',
            file_name: 'Old.Show.S01E01.mkv',
            rel_path: '/Shows/Old.Show.S01E01.mkv',
            file_size: 512 * 1024 * 1024,
            task_name: 'Shows Sync',
            created_at: '2026-01-01T12:05:00Z',
            episode_label: 'S01E01',
            meta_gc_count: 2,
          },
        ],
        today_added_count: 3,
        today_deleted_count: 1,
      }),
      'POST /api/actions/rclone-full-refresh': () => ({
        results: ['rclone-1: ok'],
      }),
    });

    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Media Drive', total_nodes: 4321 });
    const task = makeTask({
      id: 'task-1',
      name: 'Movies Sync',
      drive_id: 'drv-1',
      strm_mode: 'local',
      strm_output_dir: '/strm',
      folder_mappings: [
        {
          cloud_folder_id: 'folder-1',
          cloud_path: '/Movies',
          local_mount_path: '/mnt/movies',
          strm_sub_dir: 'movies',
        },
      ],
      last_status: '完成',
    });

    render(
      <DashboardPanel
        overview={makeOverview({ total_indexed_nodes: 9876, active_watches: 2, total_drives: 3 })}
        config={makeConfig()}
        drives={[drive]}
        tasks={[task]}
        onNavigate={onNavigate}
        onRefreshAll={onRefreshAll}
        notify={notify}
      />
    );

    // Wait for media data to load
    expect(await screen.findByText('洗版更新')).toBeInTheDocument();
    expect(screen.getByText('同名保护')).toBeInTheDocument();
    expect(screen.getByText('GC 2')).toBeInTheDocument();

    // Expand/collapse poster wall when > 8 items
    const expandBtn = screen.getByRole('button', { name: '展开全部 (9)' });
    await act(async () => {
      expandBtn.click();
    });
    expect(screen.getByRole('button', { name: '收起为单行' })).toBeInTheDocument();

    // Filter poster wall by library
    await act(async () => {
      screen.getByRole('button', { name: 'Movies' }).click();
    });
    expect(screen.getByRole('link', { name: /Dune/ })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Episode 2/ })).not.toBeInTheDocument();

    // Tasks table resolves folder_mappings and drive info
    expect(screen.getByText('/Movies → /strm/movies')).toBeInTheDocument();
    expect(screen.getByText('Media Drive · 4,321')).toBeInTheDocument();

    // Quick action: Rclone refresh
    await act(async () => {
      screen.getByRole('button', { name: /刷新 Rclone/ }).click();
    });
    expect(notify).toHaveBeenCalledWith('success', 'rclone-1: ok');

    // KPI card navigation
    await act(async () => {
      screen.getByRole('button', { name: /同步任务与联动/ }).click();
    });
    expect(onNavigate).toHaveBeenCalledWith('tasks');
  });
});
