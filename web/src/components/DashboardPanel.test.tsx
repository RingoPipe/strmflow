import { act, render, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { subscribeUnauthorized } from '../api/client';
import { setAppDomainsStateForTest } from '../stores/appDomainsStore';
import { setOverviewSnapshot } from '../stores/overviewStore';

const sectionRenderCounts = vi.hoisted(() => ({
  heroWidget: 0,
  posterWall: 0,
  recentAdded: 0,
}));

async function wrapTrackedMemo<P extends object>(
  Component: React.MemoExoticComponent<(props: P) => React.ReactNode>,
  onRender: () => void
) {
  const { memo } = await import('react');
  const Inner = Component.type;
  return memo(function TrackedMemo(props: P) {
    onRender();
    return <Inner {...props} />;
  });
}

vi.mock('./dashboard/widgets/HeroWidget', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./dashboard/widgets/HeroWidget')>();
  return {
    HeroWidget: await wrapTrackedMemo(actual.HeroWidget, () => {
      sectionRenderCounts.heroWidget += 1;
    }),
  };
});

vi.mock('./dashboard/widgets/PosterWallWidget', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./dashboard/widgets/PosterWallWidget')>();
  return {
    PosterWallWidget: await wrapTrackedMemo(actual.PosterWallWidget, () => {
      sectionRenderCounts.posterWall += 1;
    }),
  };
});

vi.mock('./dashboard/widgets/RecentAddedWidget', async (importOriginal) => {
  const actual = await importOriginal<typeof import('./dashboard/widgets/RecentAddedWidget')>();
  return {
    RecentAddedWidget: await wrapTrackedMemo(actual.RecentAddedWidget, () => {
      sectionRenderCounts.recentAdded += 1;
    }),
  };
});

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
    const mediaSignals: (AbortSignal | null | undefined)[] = [];
    const layoutSignals: (AbortSignal | null | undefined)[] = [];
    fetchMock.mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input instanceof Request ? input.url : '';
      if (url.includes('/api/dashboard/layout')) {
        layoutSignals.push(init?.signal);
      } else {
        mediaSignals.push(init?.signal);
      }
      return new Promise<Response>(() => {});
    });

    setAppDomainsStateForTest({
      config: makeConfig(),
      drives: [makeDrive()],
      tasks: [makeTask()],
    });
    const { unmount } = render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    expect(mediaSignals).toHaveLength(1);
    expect(mediaSignals[0]).toBeInstanceOf(AbortSignal);
    expect(mediaSignals[0]?.aborted).toBe(false);
    expect(layoutSignals).toHaveLength(1);
    expect(layoutSignals[0]?.aborted).toBe(false);

    unmount();

    expect(mediaSignals[0]?.aborted).toBe(true);
    expect(layoutSignals[0]?.aborted).toBe(true);
    expect(vi.getTimerCount()).toBe(0);
  });

  it('aborts in-flight requests on tab hide, skips 30s ticks while hidden, and refreshes on restore', async () => {
    const signals: (AbortSignal | null | undefined)[] = [];
    let mediaCallCount = 0;

    fetchMock.mockImplementation((input, init) => {
      const url = typeof input === 'string' ? input : input instanceof Request ? input.url : '';
      if (url.includes('/api/dashboard/layout')) {
        return Promise.resolve(jsonResponse({ layout: null }));
      }
      mediaCallCount++;
      signals.push(init?.signal);
      if (mediaCallCount === 1) {
        return new Promise<Response>(() => {});
      }
      return Promise.resolve(jsonResponse(makeMediaResp()));
    });

    setAppDomainsStateForTest({
      config: makeConfig(),
      drives: [makeDrive()],
      tasks: [makeTask()],
    });
    render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    expect(mediaCallCount).toBe(1);
    expect(signals[0]?.aborted).toBe(false);

    // Tab hides: abort in-flight request and skip 30s ticks
    act(() => {
      setVisibilityState('hidden');
    });
    expect(signals[0]?.aborted).toBe(true);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(90000);
    });
    expect(mediaCallCount).toBe(1);

    // Tab becomes visible again: refreshes immediately once
    await act(async () => {
      setVisibilityState('visible');
      await Promise.resolve();
    });
    expect(mediaCallCount).toBe(2);

    // Next 30s tick fires normally while visible
    await act(async () => {
      await vi.advanceTimersByTimeAsync(30000);
    });
    expect(mediaCallCount).toBe(3);
  });

  it('triggers centralized unauthorized listener on HTTP 401 from getDashboardMedia', async () => {
    const onUnauthorized = vi.fn();
    const unsubscribe = subscribeUnauthorized(onUnauthorized);
    fetchMock.mockResolvedValue(jsonResponse({ error: 'unauthorized' }, 401));

    try {
      setAppDomainsStateForTest({
        config: makeConfig(),
        drives: [makeDrive()],
        tasks: [makeTask()],
      });
      render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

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

    setAppDomainsStateForTest({
      config: makeConfig(),
      drives: [],
      tasks: [],
    });
    render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    const mediaLink = await screen.findByRole('link', { name: /Interstellar/ });
    expect(mediaLink).toHaveClass('rounded-lg');
    expect(mediaLink).not.toHaveClass('focus:outline-none', 'focus-visible:outline-none');
  });

  it('announces media load failures in a role="alert" banner and recovers via retry button', async () => {
    let mediaAttempt = 0;
    fetchMock.mockImplementation((input) => {
      const url = typeof input === 'string' ? input : input instanceof Request ? input.url : '';
      if (url.includes('/api/dashboard/layout')) {
        return Promise.resolve(jsonResponse({ layout: null }));
      }
      mediaAttempt += 1;
      if (mediaAttempt === 1) {
        return Promise.reject(new Error('Emby gateway timeout'));
      }
      return Promise.resolve(jsonResponse(makeMediaResp()));
    });

    setAppDomainsStateForTest({
      config: makeConfig(),
      drives: [],
      tasks: [],
    });
    render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);

    const alert = await screen.findByRole('alert');
    expect(alert).toHaveAttribute('aria-live', 'assertive');
    expect(alert).toHaveTextContent('媒体数据加载失败：Emby gateway timeout');

    const retryBtn = screen.getByRole('button', { name: '重试' });
    await act(async () => {
      retryBtn.click();
    });

    await screen.findByText('暂无新增入库动态');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});

describe('DashboardPanel decomposed sections', () => {
  it('renders KPI cards, library filter, expand/collapse poster wall, activity feeds, and tasks table', async () => {
    const onNavigate = vi.fn();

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

    setAppDomainsStateForTest({
      config: makeConfig(),
      drives: [drive],
      tasks: [task],
    });
    render(
      <DashboardPanel
        overview={makeOverview({ total_indexed_nodes: 9876, active_watches: 2, total_drives: 3 })}
        onNavigate={onNavigate}
      />
    );

    // Wait for media data to load
    expect(await screen.findByText('洗版更新')).toBeInTheDocument();
    expect(screen.getByText('同名保护')).toBeInTheDocument();
    expect(screen.getByText(/GC 2/)).toBeInTheDocument();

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

    // Hero metric navigation
    await act(async () => {
      screen.getByRole('button', { name: /Push 通道与同步任务/ }).click();
    });
    expect(onNavigate).toHaveBeenCalledWith('tasks');
  });

  it('returns null when app config is not yet loaded', () => {
    installFetchRouter({
      'GET /api/dashboard/media': () => makeMediaResp(),
    });
    setAppDomainsStateForTest({
      config: null,
      drives: [],
      tasks: [],
      approvals: [],
    });

    const { container } = render(<DashboardPanel overview={makeOverview()} onNavigate={vi.fn()} />);
    expect(container).toBeEmptyDOMElement();
  });

  it('passes loadingOverview when overview is null and forwards onOpenApprovalsModal', async () => {
    const onOpenApprovalsModal = vi.fn();
    installFetchRouter({
      'GET /api/dashboard/media': () => ({
        emby_connected: false,
        emby_summaries: [],
        latest_items: [],
        recent_added: [],
        recent_deleted: [],
        today_added_count: 0,
        today_deleted_count: 0,
      }),
    });

    setAppDomainsStateForTest({
      config: makeConfig(),
      drives: [],
      tasks: [],
      approvals: [
        {
          id: 'batch-1',
          task_id: 'task-1',
          task_name: 'Movies Sync',
          created_at: '2026-05-01T10:00:00Z',
          reason: 'circuit_breaker',
          delete_strm_paths: ['/Movies/a.strm'],
          delete_folder_paths: [],
        },
      ],
    });

    render(
      <DashboardPanel
        overview={null}
        onOpenApprovalsModal={onOpenApprovalsModal}
        onNavigate={vi.fn()}
      />
    );

    expect(screen.getByText('加载实时推送与任务...')).toBeInTheDocument();

    const approvalBtn = await screen.findByRole('button', { name: /防炸库熔断审批/ });
    await act(async () => {
      approvalBtn.click();
    });
    expect(onOpenApprovalsModal).toHaveBeenCalledTimes(1);
  });
});

describe('DashboardPanel overview render isolation', () => {
  beforeEach(() => {
    window.localStorage.clear();
    sectionRenderCounts.heroWidget = 0;
    sectionRenderCounts.posterWall = 0;
    sectionRenderCounts.recentAdded = 0;
  });

  it('skips child commits across 10 idle uptime_seconds polls and keeps media sections idle across 5 uptime_display ticks', async () => {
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
            libraries: [{ id: 'lib-1', name: 'Movies', collection_type: 'movies', item_count: 10 }],
          },
        ],
        latest_items: [],
        recent_added: [],
        recent_deleted: [],
        today_added_count: 0,
        today_deleted_count: 0,
      }),
    });

    act(() => {
      setOverviewSnapshot(
        makeOverview({
          total_indexed_nodes: 4000,
          uptime_seconds: 3600,
          uptime_display: '1h 0m',
        })
      );
    });

    const onNavigate = vi.fn();
    setAppDomainsStateForTest({
      config: makeConfig(),
      drives: [makeDrive()],
      tasks: [makeTask()],
    });

    render(<DashboardPanel onNavigate={onNavigate} />);

    expect(await screen.findByText('连续运行 1h 0m')).toBeInTheDocument();

    const baseline = { ...sectionRenderCounts };
    expect(baseline.heroWidget).toBeGreaterThan(0);
    expect(baseline.posterWall).toBeGreaterThan(0);
    expect(baseline.recentAdded).toBeGreaterThan(0);

    for (let i = 1; i <= 10; i += 1) {
      act(() => {
        setOverviewSnapshot(
          makeOverview({
            total_indexed_nodes: 4000,
            uptime_seconds: 3600 + i * 8,
            uptime_display: '1h 0m',
          })
        );
      });
    }

    expect(sectionRenderCounts).toEqual(baseline);

    for (let i = 1; i <= 5; i += 1) {
      act(() => {
        setOverviewSnapshot(
          makeOverview({
            total_indexed_nodes: 4000,
            uptime_seconds: 3680 + i * 8,
            uptime_display: `1h ${i}m`,
          })
        );
      });
    }

    expect(screen.getByText('连续运行 1h 5m')).toBeInTheDocument();
    expect(sectionRenderCounts.heroWidget).toBe(baseline.heroWidget + 5);
    expect(sectionRenderCounts.posterWall).toBe(baseline.posterWall);
    expect(sectionRenderCounts.recentAdded).toBe(baseline.recentAdded);
  });
});
