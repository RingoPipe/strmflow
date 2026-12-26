import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { SyncExecutionStats, SyncTask } from '../../types/tasks';
import {
  installFetchRouter,
  jsonResponse,
  makeConfig,
  makeDrive,
  makeTask,
} from '../../test/fixtures';
import { registerJobPollTrigger } from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';
import { type UseTaskEditorParams, useTaskEditor } from './useTaskEditor';

function makeStats(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Movies Sync',
    mode: 'full_tree',
    dry_run: false,
    strm_created: 4,
    strm_updated: 1,
    strm_deleted: 2,
    folders_fast_deleted: 0,
    meta_downloaded: 3,
    meta_uploaded: 0,
    meta_deleted_or_gc: 0,
    duplicate_siblings_spared: 0,
    wash_upgrades_refreshed: 0,
    circuit_breaker_triggered: false,
    pending_approval_id: null,
    duration_ms: 210,
    sample_actions: ['CREATE /data/strm/Movies/A.strm'],
    errors: [],
    ...overrides,
  };
}

function makeParams(overrides: Partial<UseTaskEditorParams> = {}): UseTaskEditorParams {
  return {
    tasks: [
      makeTask({
        id: 'task-1',
        name: 'Movies Sync',
        enabled: true,
        drive_id: 'drv-1',
        strm_output_dir: '/data/strm/Movies',
      }),
      makeTask({
        id: 'task-2',
        name: 'Anime Archive',
        enabled: false,
        drive_id: 'drv-2',
        strm_output_dir: '/data/strm/Anime',
      }),
    ],
    drives: [
      makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' }),
      makeDrive({ drive_id: 'drv-2', drive_name: 'Anime Drive' }),
    ],
    config: makeConfig(),
    presetDraft: null,
    onClearPresetDraft: vi.fn(),
    ...overrides,
  };
}

describe('useTaskEditor', () => {
  it('initializes drafts for create, edit (preserving empty legacy mappings), clone, and presetDraft', () => {
    const params = makeParams();
    const { result, rerender } = renderHook((props: UseTaskEditorParams) => useTaskEditor(props), {
      initialProps: params,
    });

    // openCreateTask initializes from config defaults and first drive
    act(() => {
      result.current.setEditTab('clean');
      result.current.openCreateTask();
    });
    expect(result.current.editTab).toBe('dirs');
    expect(result.current.editing).not.toBeNull();
    expect(result.current.editing?.id).toBe('');
    expect(result.current.editing?.drive_id).toBe('drv-1');
    expect(result.current.editing?.strm_output_dir).toBe('/data/strm');

    // openEditTask clones deeply and preserves empty folder_mappings for legacy tasks
    const legacyTask = makeTask({
      id: 'task-legacy',
      name: 'Legacy',
      folder_mappings: [],
      cloud_monitor_path: '/Legacy',
      cloud_monitor_folder_id: 'fld-legacy',
      local_mount_root: '/mnt/legacy',
    });
    act(() => {
      result.current.setEditTab('meta');
      result.current.openEditTask(legacyTask);
    });
    expect(result.current.editTab).toBe('dirs');
    expect(result.current.editing).not.toBe(legacyTask);
    expect(result.current.editing?.folder_mappings).toEqual([]);

    // openCloneTask clears id and appends _copy
    act(() => {
      result.current.setEditTab('filter');
      result.current.openCloneTask(legacyTask);
    });
    expect(result.current.editTab).toBe('dirs');
    expect(result.current.editing?.id).toBe('');
    expect(result.current.editing?.name).toBe('Legacy_copy');

    // presetDraft opens editor, resets tab, and calls onClearPresetDraft
    const preset: SyncTask = makeTask({ id: '', name: 'From Drive Tree' });
    rerender({ ...params, presetDraft: preset });
    expect(result.current.editing).toEqual(preset);
    expect(result.current.editTab).toBe('dirs');
    expect(params.onClearPresetDraft).toHaveBeenCalledTimes(1);
  });

  it('filters tasks by keyword, statusFilter, and driveFilter', () => {
    const params = makeParams();
    const { result } = renderHook(() => useTaskEditor(params));

    expect(result.current.filtered).toHaveLength(2);

    act(() => result.current.setStatusFilter('on'));
    expect(result.current.filtered.map((t) => t.id)).toEqual(['task-1']);

    act(() => result.current.setStatusFilter('off'));
    expect(result.current.filtered.map((t) => t.id)).toEqual(['task-2']);

    act(() => {
      result.current.setStatusFilter('all');
      result.current.setDriveFilter('drv-2');
    });
    expect(result.current.filtered.map((t) => t.id)).toEqual(['task-2']);

    act(() => {
      result.current.setDriveFilter('');
      result.current.setKw('anime');
    });
    expect(result.current.filtered.map((t) => t.id)).toEqual(['task-2']);

    // Matches strm_output_dir case-insensitively
    act(() => result.current.setKw('STRM/MOVIES'));
    expect(result.current.filtered.map((t) => t.id)).toEqual(['task-1']);
  });

  it('syncs monitor path with setMappingsOnEditing and merges deduplicated picks in confirmPickedDirs', () => {
    const params = makeParams();
    const { result } = renderHook(() => useTaskEditor(params));

    // No-op when editing is null
    act(() => {
      result.current.setMappingsOnEditing([
        { cloud_path: '/A', cloud_folder_id: 'a', strm_sub_dir: '', local_mount_path: '' },
      ]);
      result.current.confirmPickedDirs([
        { cloud_path: '/B', cloud_folder_id: 'b', strm_sub_dir: '', local_mount_path: '' },
      ]);
    });
    expect(result.current.editing).toBeNull();

    act(() => result.current.openCreateTask());

    // Initial draft has fallback '/' placeholder; confirmPickedDirs strips '/' and adds picked dirs
    act(() => {
      result.current.confirmPickedDirs([
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'fld-1',
          strm_sub_dir: 'Movies',
          local_mount_path: '',
        },
      ]);
    });
    expect(result.current.editing?.folder_mappings).toHaveLength(1);
    expect(result.current.editing?.cloud_monitor_path).toBe('/Movies');
    expect(result.current.editing?.cloud_monitor_folder_id).toBe('fld-1');

    // Duplicate cloud_path is skipped, new cloud_path is appended
    act(() => {
      result.current.confirmPickedDirs([
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'fld-dup',
          strm_sub_dir: 'Dup',
          local_mount_path: '',
        },
        {
          cloud_path: '/Series',
          cloud_folder_id: 'fld-2',
          strm_sub_dir: 'Series',
          local_mount_path: '',
        },
      ]);
    });
    expect(result.current.editing?.folder_mappings?.map((m) => m.cloud_path)).toEqual([
      '/Movies',
      '/Series',
    ]);

    // Clearing mappings resets cloud_monitor_path to '/' and folder_id to ''
    act(() => {
      result.current.setMappingsOnEditing([]);
    });
    expect(result.current.editing?.cloud_monitor_path).toBe('/');
    expect(result.current.editing?.cloud_monitor_folder_id).toBe('');
  });

  it('validates required fields, creates and updates tasks, and handles API errors without losing draft', async () => {
    const params = makeParams();
    const calls = installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/tasks': (req) => ({ ...req.body, id: 'task-created' }),
      'PUT /api/tasks/task-1': (req) => req.body,
    });

    const { result } = renderHook(() => useTaskEditor(params));

    // No-op when editing is null
    await act(async () => {
      await result.current.saveEditing();
    });
    expect(calls).toHaveLength(0);

    // Validation fails when name or strm_output_dir is blank
    act(() => {
      result.current.openCreateTask();
    });
    act(() => {
      result.current.setEditing({ ...result.current.editing!, name: '   ' });
    });
    await act(async () => {
      await result.current.saveEditing();
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '请填写任务名称与输出根目录' })
    );
    expect(calls).toHaveLength(0);

    // Create new task (POST)
    act(() => {
      result.current.setEditing({
        ...result.current.editing!,
        name: 'New Task',
        strm_output_dir: '/data/strm/New',
      });
    });
    await act(async () => {
      await result.current.saveEditing();
    });
    expect(calls.some((c) => c.method === 'POST' && c.url === '/api/tasks')).toBe(true);
    expect(result.current.editing).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '同步任务已保存' })
    );
    expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/tasks')).toHaveLength(1);

    // Update existing task (PUT)
    act(() => {
      result.current.openEditTask(params.tasks[0]);
    });
    await act(async () => {
      await result.current.saveEditing();
    });
    expect(calls.some((c) => c.method === 'PUT' && c.url === '/api/tasks/task-1')).toBe(true);
    expect(result.current.editing).toBeNull();
    expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/tasks')).toHaveLength(2);

    // Error handling keeps editing draft open and notifies error
    installFetchRouter({
      'PUT /api/tasks/task-1': () => jsonResponse({ error: 'output dir forbidden' }, 403),
    });
    act(() => {
      result.current.openEditTask(params.tasks[0]);
    });
    await act(async () => {
      await result.current.saveEditing();
    });
    expect(result.current.editing).not.toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: expect.stringContaining('output dir') })
    );
  });

  it('preserves empty folder_mappings when saving unrelated edits on a legacy task', async () => {
    const legacyTask = makeTask({
      id: 'task-legacy',
      name: 'Anime Legacy',
      folder_mappings: [],
      cloud_monitor_path: '/EMBY/EMBY/Anime',
      cloud_monitor_folder_id: 'fld-anime',
      local_mount_root: '/Y/Anime',
      poll_interval_seconds: 60,
    });
    const params = makeParams({ tasks: [legacyTask] });
    const calls = installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'PUT /api/tasks/task-legacy': (req) => req.body,
    });

    const { result } = renderHook(() => useTaskEditor(params));

    act(() => {
      result.current.openEditTask(legacyTask);
    });
    expect(result.current.editing?.folder_mappings).toEqual([]);

    act(() => {
      result.current.setEditing({
        ...result.current.editing!,
        name: 'Anime Legacy Updated',
        poll_interval_seconds: 120,
        local_mount_root: '/Z/Anime',
      });
    });

    await act(async () => {
      await result.current.saveEditing();
    });

    const putCall = calls.find((c) => c.method === 'PUT' && c.url === '/api/tasks/task-legacy');
    expect(putCall).toBeDefined();
    expect(putCall?.body).toMatchObject({
      id: 'task-legacy',
      name: 'Anime Legacy Updated',
      poll_interval_seconds: 120,
      local_mount_root: '/Z/Anime',
      cloud_monitor_path: '/EMBY/EMBY/Anime',
      folder_mappings: [],
    });
  });

  it('runs tasks asynchronously across modes, reports duplicate skips, resolves pickerDrive, and cleans up on errors', async () => {
    const params = makeParams();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);
    const task = params.tasks[0];
    let runSeq = 0;
    const outcomes = new Map<string, SyncExecutionStats>();

    const calls = installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'GET /api/approvals': () => [],
      'POST /api/tasks/task-1/run/start': (req) => {
        runSeq += 1;
        const jobId = `job-${runSeq}`;
        outcomes.set(
          jobId,
          makeStats({
            mode: req.body.mode,
            dry_run: req.body.dry_run,
            duplicate_conflicts_skipped: req.body.duplicate_policy === 'skip' ? 2 : 0,
          })
        );
        return { started: true, job_id: jobId, message: '已启动后台同步' };
      },
      'GET /api/tasks/runs/job-1': () => ({
        job_id: 'job-1',
        task_id: 'task-1',
        task_name: 'Movies Sync',
        status: 'completed',
        stats: outcomes.get('job-1') ?? null,
        error: null,
        finished_at: '2026-12-13T18:00:00Z',
      }),
      'GET /api/tasks/runs/job-2': () => ({
        job_id: 'job-2',
        task_id: 'task-1',
        task_name: 'Movies Sync',
        status: 'completed',
        stats: outcomes.get('job-2') ?? null,
        error: null,
        finished_at: '2026-12-13T18:00:01Z',
      }),
    });

    const { result } = renderHook(() => useTaskEditor(params));

    // pickerDrive resolution
    act(() => result.current.setPickerDriveId('drv-2'));
    expect(result.current.pickerDrive?.drive_name).toBe('Anime Drive');
    act(() => result.current.setPickerDriveId(null));
    expect(result.current.pickerDrive).toBeUndefined();

    // runTask starts async job, polls outcome, stores report, and notifies info when duplicates skipped
    await act(async () => {
      await result.current.runTask(task, 'full_tree', true, 'skip');
    });

    await waitFor(() => {
      expect(result.current.report?.dry_run).toBe(true);
    });
    expect(result.current.runningTaskId).toBe('');
    expect(result.current.runningLabel).toBe('');
    expect(result.current.taskForReport?.id).toBe('task-1');
    expect(calls[0].body).toEqual({
      mode: 'full_tree',
      refresh_tree_first: false,
      dry_run: true,
      duplicate_policy: 'skip',
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: expect.stringContaining('演练 · 按目录树同步'),
      })
    );
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: expect.stringContaining('跳过重名冲突 2'),
      })
    );
    expect(onTriggerJobPoll).toHaveBeenCalled();
    expect(calls.filter((c) => c.method === 'GET' && c.url === '/api/tasks')).toHaveLength(1);

    // Force generate triggers success toast when no skipped conflicts
    await act(async () => {
      await result.current.runTask(task, 'full_tree', false, 'force_generate');
    });
    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: expect.stringContaining('+4 / -2') })
      );
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: expect.stringContaining('树同步（强制生成重名项）'),
      })
    );

    // Duplicate start returns started=false and notifies without polling
    installFetchRouter({
      'POST /api/tasks/task-1/run/start': () => ({
        started: false,
        job_id: 'job-existing',
        message: '任务已有正在运行的后台同步任务',
      }),
    });
    await act(async () => {
      await result.current.runTask(task, 'full_tree', false, 'skip');
    });
    expect(result.current.runningTaskId).toBe('');
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'info',
        text: expect.stringContaining('已有正在运行的后台同步任务'),
      })
    );

    // Error during startRunTask notifies error and resets runningTaskId
    installFetchRouter({
      'POST /api/tasks/task-1/run/start': () => jsonResponse({ error: 'mount offline' }, 500),
    });
    await act(async () => {
      await result.current.runTask(task, 'full_local', false);
    });
    await waitFor(() => {
      expect(result.current.runningTaskId).toBe('');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: expect.stringContaining('mount offline') })
    );
  });

  it('tracks isDirty, switches to dirs tab on field validation errors, clears errors on edit, and locks duplicate saves', async () => {
    const params = makeParams();
    let resolveCreate!: () => void;
    let postCount = 0;
    installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/tasks': (req) => {
        postCount += 1;
        return new Promise((resolve) => {
          resolveCreate = () => resolve({ ...req.body, id: 'task-locked' });
        });
      },
    });

    const { result } = renderHook(() => useTaskEditor(params));

    act(() => {
      result.current.openCreateTask();
    });
    expect(result.current.isDirty).toBe(false);
    expect(result.current.fieldErrors).toEqual({});

    // Clear required fields and switch to schedule tab
    act(() => {
      result.current.setEditing({
        ...result.current.editing!,
        name: '',
        strm_output_dir: '',
      });
      result.current.setEditTab('schedule');
    });
    expect(result.current.isDirty).toBe(true);
    expect(result.current.editTab).toBe('schedule');

    // Save switches back to dirs tab and sets inline fieldErrors
    await act(async () => {
      await result.current.saveEditing();
    });
    expect(result.current.editTab).toBe('dirs');
    expect(result.current.fieldErrors).toEqual({
      name: '请填写任务名称',
      strm_output_dir: '请填写 STRM 输出根目录',
    });
    expect(postCount).toBe(0);

    // Editing name clears only name error
    act(() => {
      result.current.setEditing({
        ...result.current.editing!,
        name: 'Anime Sync',
      });
    });
    expect(result.current.fieldErrors).toEqual({
      strm_output_dir: '请填写 STRM 输出根目录',
    });

    // Editing strm_output_dir clears remaining error
    act(() => {
      result.current.setEditing({
        ...result.current.editing!,
        strm_output_dir: '/data/strm/Anime',
      });
    });
    expect(result.current.fieldErrors).toEqual({});

    // Double-click saveEditing only issues a single POST and locks closing while saving
    let p1!: Promise<void>;
    let p2!: Promise<void>;
    act(() => {
      p1 = result.current.saveEditing();
      p2 = result.current.saveEditing();
    });
    expect(result.current.saving).toBe(true);
    expect(postCount).toBe(1);

    act(() => {
      result.current.setEditing(null);
    });
    expect(result.current.editing).not.toBeNull();

    await act(async () => {
      resolveCreate();
      await Promise.all([p1, p2]);
    });

    expect(result.current.saving).toBe(false);
    expect(result.current.editing).toBeNull();
    expect(result.current.isDirty).toBe(false);
  });

  it('flags missing mount_check_group_id on open, blocks save, and saves cleanly once cleared to empty', async () => {
    const captured: { payload: SyncTask | null } = { payload: null };
    installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'PUT /api/tasks/task-broken-mc': ({ body }) => {
        captured.payload = body as SyncTask;
        return captured.payload;
      },
    });

    const params = makeParams({
      config: makeConfig({ mount_checks: [] }),
    });
    const { result } = renderHook(() => useTaskEditor(params));

    const legacyTask = makeTask({
      id: 'task-broken-mc',
      name: 'Legacy Broken Task',
      mount_check_group_id: 'mc-deleted-1',
    });

    act(() => {
      result.current.openEditTask(legacyTask);
    });
    expect(result.current.fieldErrors.mount_check_group_id).toContain('mc-deleted-1');

    // Saving while referencing a deleted rule is blocked and focuses dirs tab.
    act(() => {
      result.current.setEditTab('strm');
    });
    await act(async () => {
      await result.current.saveEditing();
    });
    expect(result.current.editTab).toBe('dirs');
    expect(captured.payload).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: expect.stringContaining('mc-deleted-1') })
    );

    // Clearing mount_check_group_id clears the inline error and allows saving.
    act(() => {
      result.current.setEditing({
        ...result.current.editing!,
        mount_check_group_id: '',
      });
    });
    expect(result.current.fieldErrors.mount_check_group_id).toBeUndefined();

    await act(async () => {
      await result.current.saveEditing();
    });
    expect(captured.payload).not.toBeNull();
    expect(captured.payload?.mount_check_group_id).toBe('');
    expect(result.current.editing).toBeNull();
  });

  it('initializes baseline and errors when setEditing transitions from null and handles missing requestAnimationFrame', async () => {
    const originalRaf = window.requestAnimationFrame;
    const params = makeParams({
      config: makeConfig({ mount_checks: [] }),
    });
    const { result } = renderHook(() => useTaskEditor(params));

    const draft = makeTask({
      id: '',
      name: '',
      mount_check_group_id: 'mc-orphan',
    });

    act(() => {
      result.current.setEditing(draft);
    });
    expect(result.current.isDirty).toBe(false);
    expect(result.current.fieldErrors.mount_check_group_id).toContain('mc-orphan');

    Object.defineProperty(window, 'requestAnimationFrame', {
      configurable: true,
      writable: true,
      value: undefined,
    });
    try {
      await act(async () => {
        await result.current.saveEditing();
      });
      expect(result.current.fieldErrors.name).toBe('请填写任务名称');
    } finally {
      Object.defineProperty(window, 'requestAnimationFrame', {
        configurable: true,
        writable: true,
        value: originalRaf,
      });
    }
  });

  it('preserves rapid sequential confirmPickedDirs calls and blocks draft switches while saving', async () => {
    const params = makeParams();
    let resolvePost!: () => void;
    installFetchRouter({
      'GET /api/tasks': () => [],
      'GET /api/overview': () => ({}),
      'POST /api/tasks': (req) =>
        new Promise((resolve) => {
          resolvePost = () => resolve({ ...req.body, id: 'task-saved-seq' });
        }),
    });

    const { result, unmount } = renderHook(() => useTaskEditor(params));

    act(() => {
      result.current.openCreateTask();
    });
    act(() => {
      result.current.setEditing({
        ...result.current.editing!,
        name: 'Sequential Picks',
        strm_output_dir: '/data/strm/Seq',
      });
      result.current.confirmPickedDirs([
        {
          cloud_path: '/BatchA',
          cloud_folder_id: 'fld-a',
          strm_sub_dir: 'BatchA',
          local_mount_path: '',
        },
      ]);
      result.current.confirmPickedDirs([
        {
          cloud_path: '/BatchB',
          cloud_folder_id: 'fld-b',
          strm_sub_dir: 'BatchB',
          local_mount_path: '',
        },
      ]);
    });

    expect(result.current.editing?.folder_mappings?.map((m) => m.cloud_path)).toEqual([
      '/BatchA',
      '/BatchB',
    ]);

    let savePromise!: Promise<void>;
    act(() => {
      savePromise = result.current.saveEditing();
    });
    expect(result.current.saving).toBe(true);

    // Attempting to switch or clone drafts while saving must be ignored.
    act(() => {
      result.current.openEditTask(params.tasks[0]);
      result.current.openCloneTask(params.tasks[1]);
      result.current.openCreateTask();
    });
    expect(result.current.editing?.name).toBe('Sequential Picks');

    unmount();
    await act(async () => {
      resolvePost();
      await savePromise;
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '同步任务已保存' })
    );
  });

  it('resets pickerDriveId when closing a draft or switching the draft drive_id', () => {
    const params = makeParams();
    const { result } = renderHook(() => useTaskEditor(params));

    act(() => {
      result.current.openEditTask(params.tasks[0]);
      result.current.setPickerDriveId('drv-1');
    });
    expect(result.current.pickerDriveId).toBe('drv-1');

    act(() => {
      result.current.setEditing({ ...result.current.editing!, drive_id: 'drv-2' });
    });
    expect(result.current.pickerDriveId).toBeNull();

    act(() => {
      result.current.setPickerDriveId('drv-2');
    });
    expect(result.current.pickerDriveId).toBe('drv-2');

    act(() => {
      result.current.setEditing(null);
    });
    expect(result.current.pickerDriveId).toBeNull();
  });
});
