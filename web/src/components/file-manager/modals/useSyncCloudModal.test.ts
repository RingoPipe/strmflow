import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import { getToasts } from '../../../stores/toastStore';
import { makeFmEntry, makeTask } from '../../../test/fixtures';
import type { FmSyncSelectedResp } from '../../../types/filemanager';
import { useSyncCloudModal } from './useSyncCloudModal';

function makeSyncResp(overrides: Partial<FmSyncSelectedResp> = {}): FmSyncSelectedResp {
  return {
    dry_run: false,
    output_dir: '/data/strm/Movies',
    succeeded: 2,
    failed: 0,
    strm_created: 2,
    strm_updated: 0,
    meta_downloaded: 1,
    meta_uploaded: 0,
    skipped: 0,
    messages: ['Created Movie.strm'],
    errors: [],
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('useSyncCloudModal', () => {
  it('initializes from matching drive task and falls back to standard defaults when no drive task exists', () => {
    const matchingTask = makeTask({
      id: 'task-drv1',
      drive_id: 'drv-1',
      strm_mode: 'cloud',
      cloud_link_type: 'alist',
      cloud_base_url: 'http://alist.local:5244',
      min_video_size_mb: 25,
      num_threads: 4,
      download_missing_meta: false,
      conflict_policy: 'newer_wins',
    });
    const otherTask = makeTask({ id: 'task-drv2', drive_id: 'drv-2' });

    const { result: withTask } = renderHook(() =>
      useSyncCloudModal({
        driveId: 'drv-1',
        selectedItems: [makeFmEntry({ id: 'node-1' })],
        tasks: [otherTask, matchingTask],
        defaultOutputDir: '/custom/default',
      })
    );

    expect(withTask.current.driveTasks).toHaveLength(1);
    expect(withTask.current.driveTasks[0].id).toBe('task-drv1');
    expect(withTask.current.state).toMatchObject({
      preset: 'task',
      taskId: 'task-drv1',
      outputDir: '',
      localMountRoot: '',
      strmMode: 'cloud',
      cloudLinkType: 'alist',
      cloudBaseUrl: 'http://alist.local:5244',
      minVideoSizeMb: 25,
      concurrency: 4,
      downloadMeta: false,
      conflictPolicy: 'newer_wins',
      showAdvanced: false,
    });

    const { result: withoutTask } = renderHook(() =>
      useSyncCloudModal({
        driveId: 'drv-empty',
        selectedItems: [makeFmEntry({ id: 'node-1' })],
        tasks: [otherTask],
        defaultOutputDir: '/custom/strm',
      })
    );

    expect(withoutTask.current.driveTasks).toHaveLength(0);
    expect(withoutTask.current.state).toMatchObject({
      preset: 'standard',
      taskId: '',
      outputDir: '/custom/strm',
      strmMode: 'local',
      downloadMeta: true,
      conflictPolicy: 'keep_local',
    });

    const { result: fallbackDefault } = renderHook(() =>
      useSyncCloudModal({
        driveId: 'drv-empty',
        selectedItems: [makeFmEntry({ id: 'node-1' })],
        tasks: [],
      })
    );
    expect(fallbackDefault.current.state.outputDir).toBe('/Media/strm');
  });

  it('applies presets, switches tasks, and toggles advanced options', () => {
    const taskA = makeTask({
      id: 'task-a',
      drive_id: 'drv-1',
      strm_mode: 'cloud',
      cloud_link_type: 'cd2',
      conflict_policy: 'keep_local',
      force_overwrite_strm: false,
    });
    const taskB = makeTask({
      id: 'task-b',
      drive_id: 'drv-1',
      strm_mode: 'local',
      cloud_link_type: 'custom',
      conflict_policy: 'local_upload',
      force_overwrite_strm: true,
    });

    const { result } = renderHook(() =>
      useSyncCloudModal({
        driveId: 'drv-1',
        selectedItems: [makeFmEntry({ id: 'node-1' })],
        tasks: [taskA, taskB],
      })
    );

    act(() => {
      result.current.applyPreset('strm_only');
    });
    expect(result.current.state).toMatchObject({
      preset: 'strm_only',
      downloadMeta: false,
      forceOverwriteStrm: false,
      notifyEmby: true,
      notifyRclone: false,
    });

    act(() => {
      result.current.applyPreset('force_overwrite');
    });
    expect(result.current.state).toMatchObject({
      preset: 'force_overwrite',
      downloadMeta: true,
      conflictPolicy: 'cloud_overwrite',
      forceOverwriteStrm: true,
      notifyEmby: true,
      notifyRclone: true,
    });

    act(() => {
      result.current.applyPreset('standard');
    });
    expect(result.current.state).toMatchObject({
      preset: 'standard',
      downloadMeta: true,
      conflictPolicy: 'keep_local',
      forceOverwriteStrm: false,
      notifyRclone: false,
    });

    // Switch to task B -> inherits taskB fields and sets preset to 'task'
    act(() => {
      result.current.handleTaskSelect('task-b');
    });
    expect(result.current.state).toMatchObject({
      preset: 'task',
      taskId: 'task-b',
      strmMode: 'local',
      conflictPolicy: 'local_upload',
      forceOverwriteStrm: true,
    });

    // Re-applying 'task' preset after manual edits restores taskB parameters
    act(() => {
      result.current.setField('forceOverwriteStrm', false);
      result.current.toggleAdvanced();
    });
    expect(result.current.state.forceOverwriteStrm).toBe(false);
    expect(result.current.state.showAdvanced).toBe(true);

    act(() => {
      result.current.applyPreset('task');
    });
    expect(result.current.state.forceOverwriteStrm).toBe(true);

    // Selecting empty task keeps custom settings
    act(() => {
      result.current.handleTaskSelect('');
    });
    expect(result.current.state.taskId).toBe('');
  });

  it('executes dry-run, live sync success, partial failure, and API error handling', async () => {
    const syncSpy = vi
      .spyOn(fileManagerApi, 'fmSync')
      .mockResolvedValueOnce(
        makeSyncResp({
          dry_run: true,
          strm_created: 3,
          strm_updated: 1,
          meta_downloaded: 2,
          meta_uploaded: 0,
        })
      )
      .mockResolvedValueOnce(
        makeSyncResp({
          dry_run: false,
          succeeded: 4,
          failed: 0,
          strm_created: 3,
          strm_updated: 1,
          meta_downloaded: 2,
          meta_uploaded: 1,
        })
      )
      .mockResolvedValueOnce(
        makeSyncResp({
          dry_run: false,
          succeeded: 2,
          failed: 1,
          errors: ['disk full'],
        })
      )
      .mockRejectedValueOnce(new Error('后端超时'));

    const onDone = vi.fn();

    const { result } = renderHook(() =>
      useSyncCloudModal({
        driveId: 'drv-1',
        selectedItems: [makeFmEntry({ id: 'n1' }), makeFmEntry({ id: 'n2' })],
        tasks: [],
        defaultOutputDir: '  /data/strm/Custom  ',
        onDone,
      })
    );

    act(() => {
      result.current.setField('localMountRoot', '  /mnt/gd  ');
      result.current.setField('concurrency', 0);
    });

    // 1. Dry-run
    await act(async () => {
      await result.current.runSync(true);
    });
    expect(syncSpy).toHaveBeenLastCalledWith(
      expect.objectContaining({
        drive_id: 'drv-1',
        item_ids: ['n1', 'n2'],
        output_dir: '/data/strm/Custom',
        local_mount_root: '/mnt/gd',
        dry_run: true,
        concurrency: 1,
      })
    );
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({
        type: 'info',
        text: '预演完成：预计 STRM +3/~1，元数据下载 2/上传 0',
      })
    );
    expect(onDone).not.toHaveBeenCalled();

    // 2. Live sync full success
    await act(async () => {
      await result.current.runSync(false);
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({
        type: 'success',
        text: '同步完成：STRM +3/~1，元数据下载 2/上传 1',
      })
    );
    expect(onDone).toHaveBeenCalledTimes(1);

    // 3. Live sync partial failure
    await act(async () => {
      await result.current.runSync(false);
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '同步完成（存在失败）：成功 2，失败 1' })
    );
    expect(onDone).toHaveBeenCalledTimes(2);

    // 4. API rejection
    await act(async () => {
      await result.current.runSync(false);
    });
    expect(getToasts()[getToasts().length - 1]).toEqual(
      expect.objectContaining({ type: 'error', text: '后端超时' })
    );
    expect(onDone).toHaveBeenCalledTimes(2);
    expect(result.current.state.running).toBe(false);
  });

  it('tracks isDirty across editable fields while ignoring view/runtime state and resets baseline after clean live sync', async () => {
    const syncSpy = vi
      .spyOn(fileManagerApi, 'fmSync')
      .mockResolvedValueOnce(makeSyncResp({ dry_run: true, failed: 0 }))
      .mockResolvedValueOnce(makeSyncResp({ dry_run: false, failed: 1, errors: ['partial error'] }))
      .mockRejectedValueOnce(new Error('network error'))
      .mockResolvedValueOnce(makeSyncResp({ dry_run: false, failed: 0 }));

    const taskA = makeTask({ id: 'task-a', drive_id: 'drv-1', conflict_policy: 'keep_local' });
    const taskB = makeTask({ id: 'task-b', drive_id: 'drv-1', conflict_policy: 'newer_wins' });

    const { result } = renderHook(() =>
      useSyncCloudModal({
        driveId: 'drv-1',
        selectedItems: [makeFmEntry({ id: 'n1' })],
        tasks: [taskA, taskB],
      })
    );

    expect(result.current.isDirty).toBe(false);

    // Toggling the advanced panel is view-only and should not mark the form dirty
    act(() => {
      result.current.toggleAdvanced();
    });
    expect(result.current.state.showAdvanced).toBe(true);
    expect(result.current.isDirty).toBe(false);

    // Modifying an editable field marks dirty, and reverting restores clean state
    act(() => {
      result.current.setField('outputDir', '/data/strm/Custom');
    });
    expect(result.current.isDirty).toBe(true);

    act(() => {
      result.current.setField('outputDir', '');
    });
    expect(result.current.isDirty).toBe(false);

    // Switching preset or task marks dirty
    act(() => {
      result.current.applyPreset('strm_only');
    });
    expect(result.current.isDirty).toBe(true);

    act(() => {
      result.current.handleTaskSelect('task-b');
    });
    expect(result.current.isDirty).toBe(true);

    // Dry-run leaves isDirty intact
    await act(async () => {
      await result.current.runSync(true);
    });
    expect(result.current.isDirty).toBe(true);

    // Live sync with failures leaves isDirty intact
    await act(async () => {
      await result.current.runSync(false);
    });
    expect(result.current.isDirty).toBe(true);

    // Rejected live sync leaves isDirty intact
    await act(async () => {
      await result.current.runSync(false);
    });
    expect(result.current.isDirty).toBe(true);

    // Clean live sync (failed === 0) resets the baseline snapshot
    await act(async () => {
      await result.current.runSync(false);
    });
    expect(syncSpy).toHaveBeenCalledTimes(4);
    expect(result.current.isDirty).toBe(false);

    // Subsequent edits mark dirty again relative to the new baseline
    act(() => {
      result.current.setField('notifyRclone', true);
    });
    expect(result.current.isDirty).toBe(true);
  });
});
