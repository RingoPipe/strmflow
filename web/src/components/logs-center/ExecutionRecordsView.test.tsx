import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it } from 'vitest';
import type { DashboardMediaResp } from '../../types/dashboard';
import type { SyncExecutionStats } from '../../types/tasks';
import { installFetchRouter, jsonResponse } from '../../test/fixtures';
import { ExecutionRecordsView } from './ExecutionRecordsView';
import { getToasts, clearAllToasts } from '../../stores/toastStore';

function makeStats(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Movies Sync',
    mode: 'RealtimeWebhook',
    dry_run: false,
    duration_ms: 800,
    strm_created: 0,
    strm_updated: 0,
    strm_deleted: 0,
    folders_fast_deleted: 0,
    meta_downloaded: 0,
    meta_uploaded: 0,
    meta_deleted_or_gc: 0,
    duplicate_siblings_spared: 0,
    wash_upgrades_refreshed: 0,
    circuit_breaker_triggered: false,
    pending_approval_id: null,
    sample_actions: [],
    errors: [],
    ...overrides,
  };
}

function makeMediaResp(): DashboardMediaResp {
  return {
    emby_connected: true,
    emby_summaries: [],
    latest_items: [],
    recent_added: [
      {
        id: 101,
        created_at: '2026-01-02T12:00:00Z',
        task_id: 'task-1',
        task_name: 'Movies Sync',
        action: 'added',
        media_title: 'Dune',
        episode_label: '',
        file_name: 'Dune.mkv',
        rel_path: 'Movies/Dune.strm',
        file_size: 2048,
        meta_gc_count: 0,
        poster_url: '',
        emby_web_url: '',
      },
    ],
    recent_deleted: [
      {
        id: 102,
        created_at: '2026-01-02T11:00:00Z',
        task_id: 'task-2',
        task_name: 'Shows Sync',
        action: 'deleted',
        media_title: 'Severance',
        episode_label: 'S01E01',
        file_name: 'Severance.S01E01.mkv',
        rel_path: 'Shows/Severance/S01E01.strm',
        file_size: 1024,
        meta_gc_count: 1,
        poster_url: '',
        emby_web_url: '',
      },
    ],
    today_added_count: 1,
    today_deleted_count: 1,
  };
}

describe('ExecutionRecordsView', () => {
  it('loads history and media activities, supports filtering, tab switching, detail modal, and passes axe audit', async () => {
    const user = userEvent.setup();
    const history: [string, SyncExecutionStats][] = [
      [
        '2026-01-02T12:00:00Z',
        makeStats({
          task_name: 'Movies Sync',
          mode: 'full_tree',
          strm_created: 4,
          meta_deleted_or_gc: 2,
          sample_actions: ['[+STRM] Movies/Dune.strm'],
        }),
      ],
      [
        '2026-01-02T11:30:00Z',
        makeStats({
          task_name: 'Shows Sync',
          mode: 'ScheduledIncremental',
        }),
      ],
    ];

    const calls = installFetchRouter({
      'GET /api/history': () => history,
      'GET /api/dashboard/media': () => makeMediaResp(),
    });

    const { container } = render(<ExecutionRecordsView />);

    // Wait for data to load
    expect(await screen.findByText('Movies/Dune.strm')).toBeInTheDocument();
    expect(screen.getByText('已折叠 1 条空跑')).toBeInTheDocument();
    expect(screen.getByText('+4')).toBeInTheDocument();
    expect(screen.getByText('GC 2 元数据')).toBeInTheDocument();

    // Unchecking onlyEffective reveals the empty-run batch
    await user.click(screen.getByRole('checkbox', { name: /隐藏无变更空跑/ }));
    expect(screen.getByRole('button', { name: 'Shows Sync' })).toBeInTheDocument();

    // Filter by task name
    await user.selectOptions(screen.getByLabelText('按任务筛选'), 'Movies Sync');
    expect(screen.queryByRole('button', { name: 'Shows Sync' })).not.toBeInTheDocument();

    // Open and close ExecutionDetailModal
    await user.click(screen.getByRole('button', { name: 'Movies Sync' }));
    const dialog = await screen.findByRole('dialog', { name: '执行明细 · Movies Sync' });
    expect(within(dialog).getByText('[+STRM] Movies/Dune.strm')).toBeInTheDocument();
    await user.click(within(dialog).getByRole('button', { name: '关闭弹窗' }));
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    });

    // Switch to media tab via click and filter
    await user.click(screen.getByRole('tab', { name: /媒体增删明细/ }));
    expect(screen.getByText('Dune')).toBeInTheDocument();
    expect(screen.getByText('Severance')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '仅删除/回收' }));
    expect(screen.queryByText('Dune')).not.toBeInTheDocument();
    expect(screen.getByText('Severance')).toBeInTheDocument();

    await user.type(screen.getByLabelText('按剧名、文件名或任务搜索'), 'sev');
    expect(screen.getByText('Severance')).toBeInTheDocument();
    expect(await screen.findByText('当前显示 1 条媒体增删记录')).toBeInTheDocument();

    // Manual refresh triggers API calls again
    const prevHistoryCalls = calls.filter((c) => c.url === '/api/history').length;
    const refreshBtn = screen.getByRole('button', { name: /刷新/ });
    await user.click(refreshBtn);
    await waitFor(() => {
      expect(calls.filter((c) => c.url === '/api/history').length).toBeGreaterThan(
        prevHistoryCalls
      );
      expect(refreshBtn).toHaveAttribute('aria-busy', 'false');
    });

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('notifies on history API failure and tolerates media endpoint failure gracefully', async () => {
    let failHistory = true;

    installFetchRouter({
      'GET /api/history': () => {
        if (failHistory) {
          return jsonResponse({ error: 'history unavailable' }, 500);
        }
        return [['2026-01-02T12:00:00Z', makeStats({ task_name: 'Movies Sync', strm_created: 1 })]];
      },
      'GET /api/dashboard/media': () => jsonResponse({ error: 'media down' }, 503),
    });

    const user = userEvent.setup();
    render(<ExecutionRecordsView />);

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: 'history unavailable' })
      );
    });

    // When history recovers but media still fails, history renders without error toast
    failHistory = false;
    clearAllToasts();
    await user.click(screen.getByRole('button', { name: /刷新/ }));
    expect(await screen.findByRole('button', { name: 'Movies Sync' })).toBeInTheDocument();
    expect(getToasts()).toHaveLength(0);
  });

  it('renders batch history immediately while media request is pending and requests include_emby=false', async () => {
    const user = userEvent.setup();
    let resolveMedia!: (value: DashboardMediaResp) => void;
    const mediaPromise = new Promise<DashboardMediaResp>((resolve) => {
      resolveMedia = resolve;
    });

    const calls = installFetchRouter({
      'GET /api/history': () => [
        [
          '2026-01-02T12:00:00Z',
          makeStats({
            task_name: 'Movies Sync',
            strm_created: 3,
            sample_actions: ['[+STRM] Movies/Arrival.strm'],
          }),
        ],
      ],
      'GET /api/dashboard/media?include_emby=false&limit=200': () => mediaPromise,
    });

    const { container } = render(<ExecutionRecordsView />);

    // Batch history renders and loading spinner stops while media request is still unresolved
    expect(await screen.findByText('Movies/Arrival.strm')).toBeInTheDocument();
    await waitFor(() => {
      expect(container.querySelector('.animate-spin')).toBeNull();
    });
    expect(calls.some((c) => c.url === '/api/dashboard/media?include_emby=false&limit=200')).toBe(
      true
    );
    expect(calls.some((c) => c.url === '/api/dashboard/media')).toBe(false);
    expect(getToasts()).toHaveLength(0);

    // Media tab populates independently once the media request resolves
    resolveMedia(makeMediaResp());
    await user.click(screen.getByRole('tab', { name: /媒体增删明细/ }));
    expect(await screen.findByText('Dune')).toBeInTheDocument();
    expect(screen.getByText('Severance')).toBeInTheDocument();
  });

  it('ignores stale out-of-order responses on rapid refresh and does not notify after unmount', async () => {
    const user = userEvent.setup();

    const historyResolvers: Array<(value: [string, SyncExecutionStats][]) => void> = [];
    const historyRejecters: Array<(err: unknown) => void> = [];
    const mediaResolvers: Array<(value: DashboardMediaResp) => void> = [];

    installFetchRouter({
      'GET /api/history': () =>
        new Promise<[string, SyncExecutionStats][]>((resolve, reject) => {
          historyResolvers.push(resolve);
          historyRejecters.push(reject);
        }),
      'GET /api/dashboard/media?include_emby=false&limit=200': () =>
        new Promise<DashboardMediaResp>((resolve) => {
          mediaResolvers.push(resolve);
        }),
    });

    const { unmount } = render(<ExecutionRecordsView />);
    await waitFor(() => {
      expect(historyResolvers).toHaveLength(1);
      expect(mediaResolvers).toHaveLength(1);
    });

    // Trigger rapid second refresh before first completes
    await user.click(screen.getByRole('button', { name: /刷新/ }));
    await waitFor(() => {
      expect(historyResolvers).toHaveLength(2);
      expect(mediaResolvers).toHaveLength(2);
    });

    // Resolve newer request (#2) first
    historyResolvers[1]([
      [
        '2026-01-02T13:00:00Z',
        makeStats({
          task_name: 'Newer Task',
          strm_created: 2,
          sample_actions: ['[+STRM] Movies/Newer.strm'],
        }),
      ],
    ]);
    const newerMedia = makeMediaResp();
    newerMedia.recent_added[0].media_title = 'Newer Movie';
    mediaResolvers[1](newerMedia);

    expect(await screen.findByRole('button', { name: 'Newer Task' })).toBeInTheDocument();

    // Now resolve stale request (#1) out of order; state must ignore it
    historyResolvers[0]([
      [
        '2026-01-02T10:00:00Z',
        makeStats({
          task_name: 'Stale Task',
          strm_created: 1,
          sample_actions: ['[+STRM] Movies/Stale.strm'],
        }),
      ],
    ]);
    const staleMedia = makeMediaResp();
    staleMedia.recent_added[0].media_title = 'Stale Movie';
    mediaResolvers[0](staleMedia);

    await user.click(screen.getByRole('tab', { name: /媒体增删明细/ }));
    expect(await screen.findByText('Newer Movie')).toBeInTheDocument();
    expect(screen.queryByText('Stale Movie')).not.toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: /执行批次记录/ }));
    expect(screen.getByRole('button', { name: 'Newer Task' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Stale Task' })).not.toBeInTheDocument();

    // Start a third refresh, unmount immediately, then reject it; notify must not fire
    await user.click(screen.getByRole('button', { name: /刷新/ }));
    await waitFor(() => {
      expect(historyRejecters).toHaveLength(3);
    });
    unmount();
    historyRejecters[2](new Error('post-unmount failure'));
    await Promise.resolve();
    expect(getToasts()).toHaveLength(0);
  });

  it('shows initial skeletons while listHistory is pending and preserves rows on manual refresh', async () => {
    const user = userEvent.setup();
    const historyResolvers: Array<(value: [string, SyncExecutionStats][]) => void> = [];

    installFetchRouter({
      'GET /api/history': () =>
        new Promise<[string, SyncExecutionStats][]>((resolve) => {
          historyResolvers.push(resolve);
        }),
      'GET /api/dashboard/media?include_emby=false&limit=200': () => makeMediaResp(),
    });

    const { container } = render(<ExecutionRecordsView />);

    expect(screen.getAllByRole('status').length).toBeGreaterThanOrEqual(5);
    expect(container.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);
    expect(screen.queryByText('暂无执行记录')).not.toBeInTheDocument();
    expect(screen.queryByText('+0')).not.toBeInTheDocument();

    await user.click(screen.getByRole('tab', { name: /媒体增删明细/ }));
    expect(screen.queryByText('暂无匹配的媒体增删记录')).not.toBeInTheDocument();
    expect(screen.getByText('加载媒体动态...')).toHaveClass('sr-only');

    await user.click(screen.getByRole('tab', { name: /执行批次记录/ }));

    historyResolvers[0]([
      [
        '2026-01-02T12:00:00Z',
        makeStats({
          task_name: 'Movies Sync',
          strm_created: 5,
          sample_actions: ['[+STRM] Movies/Dune.strm'],
        }),
      ],
    ]);

    expect(await screen.findByText('Movies/Dune.strm')).toBeInTheDocument();
    expect(screen.getByText('+5')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: /刷新/ }));
    await waitFor(() => {
      expect(historyResolvers).toHaveLength(2);
    });
    expect(screen.getByText('Movies/Dune.strm')).toBeInTheDocument();
    expect(screen.getByText('+5')).toBeInTheDocument();
    expect(container.querySelector('.skeleton-shimmer')).toBeNull();
  });
});
