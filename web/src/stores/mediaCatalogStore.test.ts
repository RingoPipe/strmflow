import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '../api/client';
import { mediaCatalogApi } from '../api/mediaCatalog';
import { tasksApi } from '../api/tasks';
import { notify } from './toastStore';
import {
  cacheMediaEntryDetail,
  ensureMediaMigrationTasks,
  getMediaCatalogState,
  invalidateMediaTaskCache,
  loadMediaCatalog,
  loadMediaMigrationRules,
  resetMediaCatalogStore,
  selectMediaDstTask,
  selectMediaSrcTask,
  setMediaFilter,
  setMediaMigrationRules,
  setMediaSearch,
  setMediaSubTab,
  setPosterWallDensity,
  useMediaCatalogStore,
} from './mediaCatalogStore';
import type { MediaCatalogListResp } from '../types/mediaCatalog';

vi.mock('./toastStore', () => ({
  notify: vi.fn(),
}));

function makeListResp(taskId: string, title: string): MediaCatalogListResp {
  return {
    task_id: taskId,
    task_name: taskId,
    drive_id: 'drv-1',
    has_tmdb_key: true,
    tmdb_source: 'global',
    bangumi_enabled: true,
    items: [
      {
        series_key: `${taskId}:f1`,
        task_id: taskId,
        drive_id: 'drv-1',
        folder_id: 'f1',
        folder_name: title,
        rel_path: title,
        cloud_path: `/${title}`,
        title,
        original_title: title,
        year: 2026,
        media_kind: 'tv',
        tmdb_id: 1,
        bangumi_id: null,
        status: 'Ended',
        series_ended: true,
        any_season_ended: true,
        grouping_mode: 'tmdb_default',
        grouping_label: 'TMDB 默认季',
        poster_url: '',
        has_local_poster: false,
        season_count: 1,
        version_count: 1,
        present_episodes: 12,
        expected_episodes: 12,
        aired_episodes: 12,
        ready_for_archive: true,
        latest_modified_at: 1700000000,
        total_video_files: 12,
        seasons_brief: [],
      },
    ],
  };
}

describe('mediaCatalogStore', () => {
  beforeEach(() => {
    vi.restoreAllMocks();
    resetMediaCatalogStore(true);
  });

  it('persists src/dst task, filter, density, subTab and serves cached entries without re-fetching', async () => {
    vi.spyOn(tasksApi, 'listTasks').mockResolvedValue([
      { id: 't1', name: '追新' },
      { id: 't2', name: '完结' },
      { id: 't3', name: '剧场版' },
    ] as never[]);
    const listSpy = vi
      .spyOn(mediaCatalogApi, 'listEntries')
      .mockImplementation(async (taskId) => makeListResp(taskId, `Show-${taskId}`));

    await ensureMediaMigrationTasks(false);
    expect(getMediaCatalogState().srcTaskId).toBe('t1');
    expect(getMediaCatalogState().dstTaskId).toBe('t2');
    expect(listSpy).toHaveBeenCalledTimes(1);

    // Second mount / tab switch uses cache without calling API again
    await ensureMediaMigrationTasks(false);
    expect(listSpy).toHaveBeenCalledTimes(1);

    selectMediaSrcTask('t2');
    selectMediaDstTask('t3');
    setMediaFilter('ready');
    setMediaSubTab('rules');
    setPosterWallDensity('comfortable');
    setMediaSearch('魔女');

    // Reset memory only (simulating page reload) keeps localStorage prefs
    resetMediaCatalogStore(false);
    expect(getMediaCatalogState().srcTaskId).toBe('t2');
    expect(getMediaCatalogState().dstTaskId).toBe('t3');
    expect(getMediaCatalogState().filter).toBe('ready');
    expect(getMediaCatalogState().subTab).toBe('rules');
    expect(getMediaCatalogState().density).toBe('comfortable');
  });

  it('aborts in-flight refresh when switching source task so stale response never overwrites new task', async () => {
    vi.spyOn(tasksApi, 'listTasks').mockResolvedValue([
      { id: 'tA', name: '任务A' },
      { id: 'tB', name: '任务B' },
    ] as never[]);

    let resolveA!: (v: MediaCatalogListResp) => void;
    let signalA: AbortSignal | undefined;
    const listSpy = vi
      .spyOn(mediaCatalogApi, 'listEntries')
      .mockImplementation((taskId, _rf, opts) => {
        if (taskId === 'tA') {
          signalA = opts?.signal;
          return new Promise<MediaCatalogListResp>((resolve) => {
            resolveA = resolve;
          });
        }
        return Promise.resolve(makeListResp('tB', 'TaskB-Show'));
      });

    const loadAPromise = ensureMediaMigrationTasks(false);
    await Promise.resolve();
    await Promise.resolve();
    expect(getMediaCatalogState().srcTaskId).toBe('tA');
    expect(getMediaCatalogState().loadingTaskId).toBe('tA');

    // Switch to task B while task A is still refreshing
    selectMediaSrcTask('tB');
    expect(signalA?.aborted).toBe(true);
    await vi.waitFor(() => {
      expect(getMediaCatalogState().catalogByTaskId.tB?.items[0].title).toBe('TaskB-Show');
    });

    // Even if stale task A resolves late, it must NOT pollute state or loadingTaskId
    resolveA(makeListResp('tA', 'Stale-TaskA-Show'));
    await loadAPromise;

    expect(getMediaCatalogState().srcTaskId).toBe('tB');
    expect(getMediaCatalogState().catalogByTaskId.tA).toBeUndefined();
    expect(getMediaCatalogState().loadingTaskId).toBeNull();
    expect(listSpy).toHaveBeenCalledTimes(2);
  });

  it('supports detail caching, task cache invalidation, and cached rules loading', async () => {
    const rulesSpy = vi.spyOn(mediaCatalogApi, 'listRules').mockResolvedValue([]);
    await loadMediaMigrationRules(false);
    await loadMediaMigrationRules(false);
    expect(rulesSpy).toHaveBeenCalledTimes(1);

    setMediaMigrationRules(() => [{ id: 'r1', name: '规则1' } as never]);
    expect(getMediaCatalogState().rules).toHaveLength(1);

    cacheMediaEntryDetail('t1', 'f1', { card: { folder_id: 'f1' } } as never);
    expect(getMediaCatalogState().detailByKey['t1:f1']).toBeDefined();
    invalidateMediaTaskCache('t1');
    expect(getMediaCatalogState().detailByKey['t1:f1']).toBeUndefined();

    const listSpy = vi
      .spyOn(mediaCatalogApi, 'listEntries')
      .mockResolvedValue(makeListResp('t1', 'Refreshed'));
    await loadMediaCatalog('t1', true);
    expect(getMediaCatalogState().posterBust).toBeGreaterThan(0);
    expect(listSpy).toHaveBeenCalledWith(
      't1',
      true,
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
  });

  it('notifies useMediaCatalogStore subscribers and handles no-op setters, src/dst collision, and empty ids', async () => {
    vi.spyOn(tasksApi, 'listTasks').mockResolvedValue([
      { id: 't1', name: '任务1' },
      { id: 't2', name: '任务2' },
    ] as never[]);
    vi.spyOn(mediaCatalogApi, 'listEntries').mockImplementation(async (taskId) =>
      makeListResp(taskId, `Show-${taskId}`)
    );

    const { result } = renderHook(() => useMediaCatalogStore());
    await act(async () => {
      await ensureMediaMigrationTasks(false);
    });
    expect(result.current.srcTaskId).toBe('t1');
    expect(result.current.dstTaskId).toBe('t2');

    // Selecting current dstTaskId as srcTaskId reassigns dstTaskId to another task
    await act(async () => {
      selectMediaSrcTask('t2');
      await Promise.resolve();
    });
    expect(result.current.srcTaskId).toBe('t2');
    expect(result.current.dstTaskId).toBe('t1');

    // Selecting same values are no-ops
    act(() => {
      selectMediaSrcTask('t2');
      selectMediaDstTask('t1');
      setMediaSubTab('wall');
      setMediaFilter('all');
      setPosterWallDensity('compact');
      setMediaSearch('');
    });

    // Empty taskId guards
    await loadMediaCatalog('');
    invalidateMediaTaskCache('');

    // invalidateMediaTaskCache preserves entries belonging to other tasks
    act(() => {
      cacheMediaEntryDetail('t1', 'f1', { card: { folder_id: 'f1' } } as never);
      cacheMediaEntryDetail('t2', 'f2', { card: { folder_id: 'f2' } } as never);
      invalidateMediaTaskCache('t1');
    });
    expect(result.current.detailByKey['t1:f1']).toBeUndefined();
    expect(result.current.detailByKey['t2:f2']).toBeDefined();
  });

  it('handles API errors, abort errors, cached-hit cancellation, and stale rules responses', async () => {
    const notifyMock = vi.mocked(notify);
    notifyMock.mockClear();

    // ensureMediaMigrationTasks error path
    vi.spyOn(tasksApi, 'listTasks').mockRejectedValueOnce(new Error('tasks load failed'));
    await ensureMediaMigrationTasks(true);
    expect(notifyMock).toHaveBeenCalledWith('error', 'tasks load failed');

    // loadMediaCatalog non-abort error path
    vi.spyOn(mediaCatalogApi, 'listEntries').mockRejectedValueOnce(new Error('scan failed'));
    await loadMediaCatalog('t1', true);
    expect(getMediaCatalogState().loadingTaskId).toBeNull();
    expect(notifyMock).toHaveBeenCalledWith('error', 'scan failed');

    // loadMediaCatalog AbortError is silently ignored
    notifyMock.mockClear();
    const abortErr = new Error('aborted');
    abortErr.name = 'AbortError';
    vi.spyOn(mediaCatalogApi, 'listEntries').mockRejectedValueOnce(abortErr);
    await loadMediaCatalog('t1', true);
    expect(notifyMock).not.toHaveBeenCalled();

    // Cached entry hit while another task is loading cancels in-flight load and clears loadingTaskId
    vi.spyOn(mediaCatalogApi, 'listEntries').mockResolvedValueOnce(makeListResp('t1', 'Cached'));
    await loadMediaCatalog('t1', false);
    vi.spyOn(mediaCatalogApi, 'listEntries').mockImplementationOnce(
      () => new Promise<MediaCatalogListResp>(() => {})
    );
    void loadMediaCatalog('t2', false);
    expect(getMediaCatalogState().loadingTaskId).toBe('t2');
    await loadMediaCatalog('t1', false);
    expect(getMediaCatalogState().loadingTaskId).toBeNull();

    // loadMediaMigrationRules error path and stale request discard
    vi.spyOn(mediaCatalogApi, 'listRules').mockRejectedValueOnce(new Error('rules failed'));
    await loadMediaMigrationRules(true);
    expect(getMediaCatalogState().rulesLoading).toBe(false);
    expect(notifyMock).toHaveBeenCalledWith('error', 'rules failed');

    let rejectStale!: (err: Error) => void;
    vi.spyOn(mediaCatalogApi, 'listRules')
      .mockImplementationOnce(
        () =>
          new Promise((_, reject) => {
            rejectStale = reject;
          })
      )
      .mockResolvedValueOnce([{ id: 'r-fresh', name: '新规则' } as never]);

    notifyMock.mockClear();
    const stalePromise = loadMediaMigrationRules(true);
    const freshPromise = loadMediaMigrationRules(true);
    await freshPromise;
    rejectStale(new Error('stale rules err'));
    await stalePromise;
    expect(getMediaCatalogState().rules).toHaveLength(1);
    expect(notifyMock).not.toHaveBeenCalled();
  });

  it('discards in-flight ensureMediaMigrationTasks responses after resetMediaCatalogStore and supersedes in-flight rules loads on local mutation', async () => {
    const notifyMock = vi.mocked(notify);
    notifyMock.mockClear();

    let resolveTasks!: (tasks: never[]) => void;
    const listEntriesSpy = vi
      .spyOn(mediaCatalogApi, 'listEntries')
      .mockResolvedValue(makeListResp('t1', 'ShouldNotLoad'));
    vi.spyOn(tasksApi, 'listTasks').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveTasks = resolve;
        })
    );

    const tasksPromise = ensureMediaMigrationTasks(true);
    resetMediaCatalogStore(true);

    resolveTasks([{ id: 't1', name: 'Stale Task' } as never]);
    await tasksPromise;

    expect(getMediaCatalogState().tasksLoaded).toBe(false);
    expect(getMediaCatalogState().tasks).toEqual([]);
    expect(listEntriesSpy).not.toHaveBeenCalled();

    // Local setMediaMigrationRules supersedes an in-flight loadMediaMigrationRules
    let resolveRules!: (rules: never[]) => void;
    vi.spyOn(mediaCatalogApi, 'listRules').mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveRules = resolve;
        })
    );

    const rulesLoadPromise = loadMediaMigrationRules(true);
    expect(getMediaCatalogState().rulesLoading).toBe(true);

    setMediaMigrationRules(() => [{ id: 'r-local', name: '本地规则' } as never]);
    expect(getMediaCatalogState().rulesLoading).toBe(false);
    expect(getMediaCatalogState().rules).toHaveLength(1);

    resolveRules([{ id: 'r-stale', name: '过期规则' } as never]);
    await rulesLoadPromise;

    expect(getMediaCatalogState().rules?.[0]?.id).toBe('r-local');
    expect(getMediaCatalogState().rulesLoading).toBe(false);
  });

  it('suppresses 401 unauthorized error toasts and bounds detailByKey cache size', async () => {
    const notifyMock = vi.mocked(notify);
    notifyMock.mockClear();

    const unauthErr = new ApiError('Unauthorized', 401);
    vi.spyOn(tasksApi, 'listTasks').mockRejectedValueOnce(unauthErr);
    await ensureMediaMigrationTasks(true);

    vi.spyOn(mediaCatalogApi, 'listEntries').mockRejectedValueOnce(unauthErr);
    await loadMediaCatalog('t1', true);

    vi.spyOn(mediaCatalogApi, 'listRules').mockRejectedValueOnce(unauthErr);
    await loadMediaMigrationRules(true);

    expect(notifyMock).not.toHaveBeenCalled();

    for (let i = 1; i <= 210; i += 1) {
      cacheMediaEntryDetail('t1', `folder-${i}`, { card: { folder_id: `folder-${i}` } } as never);
    }
    const keys = Object.keys(getMediaCatalogState().detailByKey);
    expect(keys).toHaveLength(200);
    expect(getMediaCatalogState().detailByKey['t1:folder-1']).toBeUndefined();
    expect(getMediaCatalogState().detailByKey['t1:folder-210']).toBeDefined();
  });
});
