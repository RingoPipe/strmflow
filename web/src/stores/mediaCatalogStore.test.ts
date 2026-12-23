import { beforeEach, describe, expect, it, vi } from 'vitest';
import { mediaCatalogApi } from '../api/mediaCatalog';
import { tasksApi } from '../api/tasks';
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
});
