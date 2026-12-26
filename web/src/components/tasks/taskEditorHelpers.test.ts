import { describe, expect, it } from 'vitest';
import { makeTask } from '../../test/fixtures';
import type { SyncExecutionStats } from '../../types/tasks';
import {
  applyMappingsToTask,
  cloneTaskAsDraft,
  filterTasks,
  formatTaskRunCompletionToast,
  formatTaskRunLabel,
  mergePickedDirs,
} from './taskEditorHelpers';

function makeSyncExecutionStats(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Movies',
    mode: 'full_tree',
    dry_run: false,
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
    duration_ms: 100,
    sample_actions: [],
    errors: [],
    ...overrides,
  };
}

describe('taskEditorHelpers', () => {
  it('applies folder mappings and falls back to root monitor path when empty', () => {
    const base = makeTask({
      cloud_monitor_path: '/Old',
      cloud_monitor_folder_id: 'old-id',
    });

    const withMappings = applyMappingsToTask(base, [
      {
        cloud_path: '/Anime',
        cloud_folder_id: 'fld-anime',
        strm_sub_dir: 'Anime',
        local_mount_path: '',
      },
    ]);
    expect(withMappings.cloud_monitor_path).toBe('/Anime');
    expect(withMappings.cloud_monitor_folder_id).toBe('fld-anime');

    const cleared = applyMappingsToTask(base, []);
    expect(cleared.folder_mappings).toEqual([]);
    expect(cleared.cloud_monitor_path).toBe('/');
    expect(cleared.cloud_monitor_folder_id).toBe('');
  });

  it('merges picked directories while stripping root placeholder and deduplicating paths', () => {
    const rootOnlyTask = makeTask({
      folder_mappings: [
        {
          cloud_path: '/',
          cloud_folder_id: '',
          strm_sub_dir: '',
          local_mount_path: '',
        },
      ],
    });
    const mergedFromRoot = mergePickedDirs(rootOnlyTask, [
      {
        cloud_path: '/Movies',
        cloud_folder_id: 'f-movies',
        strm_sub_dir: 'Movies',
        local_mount_path: '',
      },
    ]);
    expect(mergedFromRoot).toHaveLength(1);
    expect(mergedFromRoot[0].cloud_path).toBe('/Movies');

    const existingTask = makeTask({
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'f-movies',
          strm_sub_dir: 'Movies',
          local_mount_path: '',
        },
      ],
    });
    const deduped = mergePickedDirs(existingTask, [
      {
        cloud_path: '/Movies',
        cloud_folder_id: 'f-movies-dup',
        strm_sub_dir: 'Dup',
        local_mount_path: '',
      },
      {
        cloud_path: '/TV',
        cloud_folder_id: 'f-tv',
        strm_sub_dir: 'TV',
        local_mount_path: '',
      },
    ]);
    expect(deduped.map((m) => m.cloud_path)).toEqual(['/Movies', '/TV']);
    expect(deduped[0].cloud_folder_id).toBe('f-movies');
  });

  it('deep-clones a task as a new draft with empty id and _copy suffix', () => {
    const original = makeTask({
      id: 'task-99',
      name: 'Cinema',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'f1',
          strm_sub_dir: 'Movies',
          local_mount_path: '',
        },
      ],
    });
    const cloned = cloneTaskAsDraft(original);

    expect(cloned.id).toBe('');
    expect(cloned.name).toBe('Cinema_copy');
    expect(cloned.folder_mappings).not.toBe(original.folder_mappings);
    expect(cloned.folder_mappings).toBeDefined();
    if (cloned.folder_mappings) {
      cloned.folder_mappings[0].cloud_path = '/Changed';
    }
    expect(original.folder_mappings?.[0]?.cloud_path).toBe('/Movies');
  });

  it('filters tasks by status, drive, and case-insensitive keyword on name or output dir', () => {
    const t1 = makeTask({
      id: 't1',
      name: 'Anime 4K',
      enabled: true,
      drive_id: 'drv-1',
      strm_output_dir: '/media/anime',
    });
    const t2 = makeTask({
      id: 't2',
      name: 'Movies HD',
      enabled: false,
      drive_id: 'drv-2',
      strm_output_dir: '/media/cinema',
    });
    const tasks = [t1, t2];

    expect(filterTasks(tasks, { kw: '', statusFilter: 'all', driveFilter: '' })).toEqual(tasks);
    expect(filterTasks(tasks, { kw: '', statusFilter: 'on', driveFilter: '' })).toEqual([t1]);
    expect(filterTasks(tasks, { kw: '', statusFilter: 'off', driveFilter: '' })).toEqual([t2]);
    expect(filterTasks(tasks, { kw: '', statusFilter: 'all', driveFilter: 'drv-2' })).toEqual([t2]);
    expect(filterTasks(tasks, { kw: '  CINEMA ', statusFilter: 'all', driveFilter: '' })).toEqual([
      t2,
    ]);
    expect(filterTasks(tasks, { kw: 'anime', statusFilter: 'on', driveFilter: 'drv-1' })).toEqual([
      t1,
    ]);
    expect(filterTasks(tasks, { kw: 'nonexistent', statusFilter: 'all', driveFilter: '' })).toEqual(
      []
    );
  });

  it('formats run labels for all trigger modes, duplicate policies, and dry-run flag', () => {
    expect(formatTaskRunLabel('full_local', false, 'skip')).toBe('本地挂载扫描');
    expect(formatTaskRunLabel('full_local', true, 'skip')).toBe('演练 · 本地挂载扫描');
    expect(formatTaskRunLabel('incremental_api', false, 'skip')).toBe('增量同步');
    expect(formatTaskRunLabel('incremental_api', true, 'skip')).toBe('演练 · 增量同步');
    expect(formatTaskRunLabel('full_tree', false, 'skip')).toBe('按目录树同步');
    expect(formatTaskRunLabel('full_tree', false, 'force_generate')).toBe(
      '树同步（强制生成重名项）'
    );
    expect(formatTaskRunLabel('full_tree', true, 'force_generate')).toBe(
      '演练 · 树同步（强制生成重名项）'
    );
  });

  it('formats completion toasts for clean, duplicate-skipped, oversize-skipped, and combined runs', () => {
    const clean = formatTaskRunCompletionToast(
      'Movies',
      makeSyncExecutionStats({
        strm_created: 5,
        strm_deleted: 1,
        duplicate_conflicts_skipped: 0,
        meta_oversize_skipped: 0,
        duration_ms: 420,
      })
    );
    expect(clean).toEqual({ type: 'success', message: 'Movies: +5 / -1 (420ms)' });

    const dupOnly = formatTaskRunCompletionToast(
      'Movies',
      makeSyncExecutionStats({
        strm_created: 2,
        strm_deleted: 0,
        duplicate_conflicts_skipped: 3,
        meta_oversize_skipped: 0,
        duration_ms: 100,
      })
    );
    expect(dupOnly).toEqual({
      type: 'info',
      message: 'Movies: +2 / -0，跳过重名冲突 3 (100ms)',
    });

    const oversizeOnly = formatTaskRunCompletionToast(
      'Movies',
      makeSyncExecutionStats({
        strm_created: 1,
        strm_deleted: 0,
        duplicate_conflicts_skipped: 0,
        meta_oversize_skipped: 4,
        duration_ms: 250,
      })
    );
    expect(oversizeOnly).toEqual({
      type: 'info',
      message: 'Movies: +1 / -0，跳过超大元数据 4 (250ms)',
    });

    const combined = formatTaskRunCompletionToast(
      'Movies',
      makeSyncExecutionStats({
        strm_created: 1,
        strm_deleted: 2,
        duplicate_conflicts_skipped: 2,
        meta_oversize_skipped: 3,
        duration_ms: 300,
      })
    );
    expect(combined).toEqual({
      type: 'info',
      message: 'Movies: +1 / -2，跳过重名冲突 2，跳过超大元数据 3 (300ms)',
    });
  });
});
