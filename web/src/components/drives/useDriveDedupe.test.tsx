import type { ReactNode } from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../types/common';
import type { DriveDedupeReport, DriveDuplicatesSummary } from '../../types/drives';
import { drivesApi } from '../../api/drives';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useDriveDedupe } from './useDriveDedupe';
import * as appDomainsStore from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';

function makeSummary(overrides: Partial<DriveDuplicatesSummary> = {}): DriveDuplicatesSummary {
  return {
    groups: [
      {
        drive_id: 'drv-1',
        parent_id: 'root',
        parent_path: '/Media',
        name: 'Movies',
        is_dir: true,
        count: 2,
        node_ids: ['d1', 'd2'],
        conflict_kind: 'dir_duplicate',
        nodes: [],
      },
      {
        drive_id: 'drv-1',
        parent_id: 'd1',
        parent_path: '/Media/Movies',
        name: 'Film.mkv',
        is_dir: false,
        count: 2,
        node_ids: ['f1', 'f2'],
        conflict_kind: 'file_size_mismatch',
        nodes: [],
      },
      {
        drive_id: 'drv-1',
        parent_id: 'd1',
        parent_path: '/Media/Movies',
        name: 'Empty.nfo',
        is_dir: false,
        count: 2,
        node_ids: ['z1', 'z2'],
        conflict_kind: 'file_has_zero_byte',
        nodes: [],
      },
      {
        drive_id: 'drv-1',
        parent_id: 'd1',
        parent_path: '/Media/Movies',
        name: 'Poster.jpg',
        is_dir: false,
        count: 2,
        node_ids: ['i1', 'i2'],
        conflict_kind: 'file_identical',
        nodes: [],
      },
    ],
    total_duplicate_groups: 4,
    duplicate_dir_groups: 1,
    duplicate_file_identical_groups: 1,
    duplicate_file_mismatch_groups: 1,
    duplicate_file_zero_groups: 1,
    standalone_zero_byte_files: 0,
    empty_dirs: 0,
    account_read_only: false,
    ...overrides,
  };
}

function makeReport(overrides: Partial<DriveDedupeReport> = {}): DriveDedupeReport {
  return {
    drive_id: 'drv-1',
    drive_name: 'Media Drive',
    dry_run: true,
    duration_ms: 85,
    dirs_merged: 1,
    children_moved: 3,
    duplicate_dirs_trashed: 1,
    identical_files_trashed: 1,
    mismatch_files_trashed: 0,
    mismatch_files_renamed: 0,
    mismatch_groups_skipped: 1,
    zero_byte_files_trashed: 1,
    empty_dirs_trashed: 0,
    remaining_duplicate_groups: 1,
    actions: [],
    errors: [],
    ...overrides,
  };
}

function makeDedupeJob(targetId: string): ActiveJob {
  return {
    id: `job-${targetId}`,
    kind: 'drive_dedupe',
    target_id: targetId,
    target_name: `Drive ${targetId}`,
    action_label: '一键整合',
    phase: '合并中',
    processed: 5,
    total: 10,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 3,
    state: 'running',
    can_pause: false,
    can_cancel: true,
  };
}

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

describe('useDriveDedupe', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('loads duplicates, switches tab, filters groups by conflict_kind, and ignores empty drive ID', async () => {
    const summary = makeSummary();
    const inspectSpy = vi.spyOn(drivesApi, 'inspectDuplicates').mockResolvedValue(summary);
    const onSwitchToDuplicatesTab = vi.fn();

    const { result } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          onSwitchToDuplicatesTab,
        }),
      { wrapper }
    );

    // Empty drive ID is a no-op
    await act(async () => {
      await result.current.loadDuplicates('');
    });
    expect(inspectSpy).not.toHaveBeenCalled();

    await act(async () => {
      await result.current.loadDuplicates('drv-2');
    });

    expect(inspectSpy).toHaveBeenCalledWith(
      'drv-2',
      expect.objectContaining({ signal: expect.any(AbortSignal) })
    );
    expect(onSwitchToDuplicatesTab).toHaveBeenCalledTimes(1);
    expect(result.current.dupDriveId).toBe('drv-2');
    expect(result.current.dupSummary).toEqual(summary);
    expect(result.current.loadingDup).toBe(false);
    expect(result.current.filteredDuplicates).toHaveLength(4);

    act(() => result.current.setDupFilter('dir_duplicate'));
    expect(result.current.filteredDuplicates.map((g) => g.name)).toEqual(['Movies']);

    act(() => result.current.setDupFilter('file_size_mismatch'));
    expect(result.current.filteredDuplicates.map((g) => g.name)).toEqual(['Film.mkv']);

    act(() => result.current.setDupFilter('file_has_zero_byte'));
    expect(result.current.filteredDuplicates.map((g) => g.name)).toEqual(['Empty.nfo']);

    act(() => result.current.setDupFilter('file_identical'));
    expect(result.current.filteredDuplicates.map((g) => g.name)).toEqual(['Poster.jpg']);
  });

  it('aborts superseded inspectDuplicates requests, ignores AbortError, and aborts on unmount', async () => {
    const signals: AbortSignal[] = [];
    let resolveSecond!: (value: DriveDuplicatesSummary) => void;
    const inspectSpy = vi.spyOn(drivesApi, 'inspectDuplicates').mockImplementation((did, opts) => {
      if (opts?.signal) signals.push(opts.signal);
      if (did === 'drv-1') {
        return new Promise((_resolve, reject) => {
          opts?.signal?.addEventListener('abort', () => {
            reject(Object.assign(new Error('Aborted'), { name: 'AbortError' }));
          });
        });
      }
      return new Promise((resolve) => {
        resolveSecond = resolve;
      });
    });

    const { result, unmount } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      { wrapper }
    );

    act(() => {
      void result.current.loadDuplicates('drv-1');
    });
    expect(result.current.loadingDup).toBe(true);

    // Start second request before first finishes -> first signal should abort
    act(() => {
      void result.current.loadDuplicates('drv-2');
    });
    expect(signals).toHaveLength(2);
    expect(signals[0].aborted).toBe(true);
    expect(signals[1].aborted).toBe(false);
    expect(getToasts()).toHaveLength(0);

    // Resolve second request
    const secondSummary = makeSummary({ total_duplicate_groups: 1 });
    await act(async () => {
      resolveSecond(secondSummary);
    });
    expect(result.current.dupSummary).toEqual(secondSummary);
    expect(result.current.loadingDup).toBe(false);

    // Start a third request and unmount before completion -> signal aborts cleanly
    inspectSpy.mockImplementationOnce((_did, opts) => {
      if (opts?.signal) signals.push(opts.signal);
      return new Promise(() => {});
    });
    act(() => {
      void result.current.loadDuplicates('drv-3');
    });
    expect(signals).toHaveLength(3);
    unmount();
    expect(signals[2].aborted).toBe(true);
    expect(getToasts()).toHaveLength(0);
  });

  it('notifies error when inspectDuplicates fails with non-abort error', async () => {
    vi.spyOn(drivesApi, 'inspectDuplicates').mockRejectedValue(new Error('目录树损坏'));

    const { result } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      { wrapper }
    );

    await act(async () => {
      await result.current.loadDuplicates('drv-1');
    });

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '目录树损坏' })
    );
    expect(result.current.loadingDup).toBe(false);
  });

  it('auto-loads presetDupDriveId and clears it via onClearPresetDupDriveId', async () => {
    const inspectSpy = vi.spyOn(drivesApi, 'inspectDuplicates').mockResolvedValue(makeSummary());
    const onClearPresetDupDriveId = vi.fn();
    const onSwitchToDuplicatesTab = vi.fn();

    renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          presetDupDriveId: 'drv-preset',
          onClearPresetDupDriveId,
          onSwitchToDuplicatesTab,
        }),
      { wrapper }
    );

    await waitFor(() => {
      expect(inspectSpy).toHaveBeenCalledWith(
        'drv-preset',
        expect.objectContaining({ signal: expect.any(AbortSignal) })
      );
    });
    expect(onClearPresetDupDriveId).toHaveBeenCalledTimes(1);
    expect(onSwitchToDuplicatesTab).toHaveBeenCalledTimes(1);
  });

  it('refreshes all and reloads duplicates when a drive_dedupe job finishes for the current drive', async () => {
    const inspectSpy = vi.spyOn(drivesApi, 'inspectDuplicates').mockResolvedValue(makeSummary());
    const refreshSpy = vi
      .spyOn(appDomainsStore, 'refreshDrivesDomain')
      .mockResolvedValue(undefined);

    const { rerender } = renderHook(
      ({ activeJobs }: { activeJobs: ActiveJob[] }) =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs,
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      {
        initialProps: { activeJobs: [makeDedupeJob('drv-1'), makeDedupeJob('drv-other')] },
        wrapper,
      }
    );

    // Other drive's dedupe finishes -> refreshes all, does not reload drv-1 duplicates
    rerender({ activeJobs: [makeDedupeJob('drv-1')] });
    await waitFor(() => {
      expect(refreshSpy).toHaveBeenCalledTimes(1);
    });
    expect(inspectSpy).not.toHaveBeenCalled();

    // Current drive's dedupe finishes -> refreshes all AND reloads drv-1 duplicates
    rerender({ activeJobs: [] });
    await waitFor(() => {
      expect(refreshSpy).toHaveBeenCalledTimes(2);
      expect(inspectSpy).toHaveBeenCalledWith(
        'drv-1',
        expect.objectContaining({ signal: expect.any(AbortSignal) })
      );
    });
  });

  it('runs dry-run preview without confirmation and handles dry-run API errors', async () => {
    const report = makeReport({ remaining_duplicate_groups: 2 });
    const runSpy = vi.spyOn(drivesApi, 'runDriveDedupe').mockResolvedValueOnce(report);

    const { result } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      { wrapper }
    );

    await act(async () => {
      await result.current.runDedupeAction(true);
    });

    expect(runSpy).toHaveBeenCalledWith('drv-1', expect.objectContaining({ dry_run: true }));
    expect(result.current.dedupeReport).toEqual(report);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '预览完成，预计剩余重名组：2' })
    );
    expect(result.current.runningDedupe).toBe(false);

    // Error path
    runSpy.mockRejectedValueOnce(new Error('预览超时'));
    await act(async () => {
      await result.current.runDedupeAction(true);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '预览超时' })
    );
    expect(result.current.runningDedupe).toBe(false);
  });

  it('guards live dedupe execution with confirmation dialog, supports path prefix scope, and handles started=false', async () => {
    const user = userEvent.setup();
    const startSpy = vi
      .spyOn(drivesApi, 'startDriveDedupe')
      .mockResolvedValueOnce({ started: true, message: '已启动后台整合' })
      .mockResolvedValueOnce({ started: false, message: '已有运行中的整合任务' });
    const triggerJobPoll = vi.fn();
    appDomainsStore.registerJobPollTrigger(triggerJobPoll);

    const { result } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      { wrapper }
    );

    act(() => {
      result.current.setShowDedupeModal(true);
      result.current.setDedupeOpts({
        ...result.current.dedupeOpts,
        path_prefix: ' /Movies ',
      });
    });

    // Cancel confirmation -> no API call
    let actionPromise: Promise<void>;
    act(() => {
      actionPromise = result.current.runDedupeAction(false);
    });
    expect(await screen.findByText(/目录「\/Movies」/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await actionPromise!;
    });
    expect(startSpy).not.toHaveBeenCalled();
    expect(result.current.showDedupeModal).toBe(true);

    // Confirm -> calls startDriveDedupe(dry_run: false), notifies success, polls jobs, closes modal
    act(() => {
      actionPromise = result.current.runDedupeAction(false);
    });
    await user.click(await screen.findByRole('button', { name: '开始整合' }));
    await act(async () => {
      await actionPromise!;
    });

    expect(startSpy).toHaveBeenCalledWith(
      'drv-1',
      expect.objectContaining({ dry_run: false, path_prefix: ' /Movies ' })
    );
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已启动后台整合' })
    );
    expect(triggerJobPoll).toHaveBeenCalledTimes(1);
    expect(result.current.showDedupeModal).toBe(false);

    // Second run with empty path_prefix and started: false -> notifies 'info'
    act(() => {
      result.current.setDedupeOpts({ ...result.current.dedupeOpts, path_prefix: '' });
    });
    act(() => {
      actionPromise = result.current.runDedupeAction(false);
    });
    expect(await screen.findByText(/整个网盘/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '开始整合' }));
    await act(async () => {
      await actionPromise!;
    });

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已有运行中的整合任务' })
    );
    expect(triggerJobPoll).toHaveBeenCalledTimes(2);
  });

  it('ignores runDedupeAction when dupDriveId is empty', async () => {
    const runSpy = vi.spyOn(drivesApi, 'runDriveDedupe');
    const startSpy = vi.spyOn(drivesApi, 'startDriveDedupe');

    const { result } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: '',
          activeJobs: [],
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      { wrapper }
    );

    await act(async () => {
      await result.current.runDedupeAction(true);
      await result.current.runDedupeAction(false);
    });

    expect(runSpy).not.toHaveBeenCalled();
    expect(startSpy).not.toHaveBeenCalled();
  });

  it('prevents duplicate concurrent dry-run actions and ignores stale dry-run results after drive switch or unmount', async () => {
    let resolveDryRun!: (value: DriveDedupeReport) => void;
    const runSpy = vi.spyOn(drivesApi, 'runDriveDedupe').mockImplementation(
      () =>
        new Promise<DriveDedupeReport>((resolve) => {
          resolveDryRun = resolve;
        })
    );
    vi.spyOn(drivesApi, 'inspectDuplicates').mockResolvedValue(makeSummary());

    const { result, unmount } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      { wrapper }
    );

    act(() => {
      void result.current.runDedupeAction(true);
      void result.current.runDedupeAction(true);
    });
    expect(runSpy).toHaveBeenCalledTimes(1);
    expect(result.current.runningDedupe).toBe(true);

    // Switch drive while dry-run is in flight -> invalidates stale run
    await act(async () => {
      await result.current.loadDuplicates('drv-2');
    });
    expect(result.current.runningDedupe).toBe(false);

    await act(async () => {
      resolveDryRun(makeReport({ drive_id: 'drv-1', remaining_duplicate_groups: 9 }));
    });
    expect(result.current.dedupeReport).toBeNull();
    expect(getToasts()).toHaveLength(0);

    // Unmount while dry-run is in flight -> ignores post-unmount resolution
    act(() => {
      void result.current.runDedupeAction(true);
    });
    unmount();
    await act(async () => {
      resolveDryRun(makeReport({ drive_id: 'drv-2', remaining_duplicate_groups: 3 }));
    });
    expect(getToasts()).toHaveLength(0);
  });

  it('ignores non-abort errors from superseded inspectDuplicates requests', async () => {
    let rejectFirst!: (err: Error) => void;
    let resolveSecond!: (summary: DriveDuplicatesSummary) => void;
    vi.spyOn(drivesApi, 'inspectDuplicates').mockImplementation((did) => {
      if (did === 'drv-1') {
        return new Promise((_resolve, reject) => {
          rejectFirst = reject;
        });
      }
      return new Promise((resolve) => {
        resolveSecond = resolve;
      });
    });

    const { result } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      { wrapper }
    );

    act(() => {
      void result.current.loadDuplicates('drv-1');
    });
    act(() => {
      void result.current.loadDuplicates('drv-2');
    });

    await act(async () => {
      rejectFirst(new Error('旧请求超时'));
    });
    expect(getToasts()).toHaveLength(0);
    expect(result.current.loadingDup).toBe(true);

    const fresh = makeSummary({ total_duplicate_groups: 2 });
    await act(async () => {
      resolveSecond(fresh);
    });
    expect(result.current.dupSummary).toEqual(fresh);
    expect(result.current.loadingDup).toBe(false);
  });

  it('ignores whitespace-only drive IDs and clears stale dupSummary when switching drives', async () => {
    const inspectSpy = vi
      .spyOn(drivesApi, 'inspectDuplicates')
      .mockResolvedValueOnce(makeSummary({ total_duplicate_groups: 4 }))
      .mockRejectedValueOnce(new Error('新网盘不可用'));

    const { result } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      { wrapper }
    );

    await act(async () => {
      await result.current.loadDuplicates('   ');
    });
    expect(inspectSpy).not.toHaveBeenCalled();

    await act(async () => {
      await result.current.loadDuplicates('drv-1');
    });
    expect(result.current.dupSummary?.total_duplicate_groups).toBe(4);

    await act(async () => {
      await result.current.loadDuplicates('drv-2');
    });
    expect(result.current.dupDriveId).toBe('drv-2');
    expect(result.current.dupSummary).toBeNull();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '新网盘不可用' })
    );
  });

  it('normalizes malformed inspectDuplicates and runDriveDedupe payloads safely', async () => {
    vi.spyOn(drivesApi, 'inspectDuplicates').mockResolvedValueOnce({
      groups: null as unknown as DriveDuplicatesSummary['groups'],
      total_duplicate_groups: Number.NaN,
      duplicate_dir_groups: -3,
      duplicate_file_identical_groups: undefined as unknown as number,
      duplicate_file_mismatch_groups: 2,
      duplicate_file_zero_groups: 0,
      standalone_zero_byte_files: Number.POSITIVE_INFINITY,
      empty_dirs: -1,
      account_read_only: true,
    });
    vi.spyOn(drivesApi, 'runDriveDedupe').mockResolvedValueOnce({
      drive_id: 'drv-1',
      drive_name: 'Broken Payload Drive',
      dry_run: true,
      duration_ms: Number.NaN,
      dirs_merged: -2,
      children_moved: 1,
      duplicate_dirs_trashed: 0,
      identical_files_trashed: 0,
      mismatch_files_trashed: 0,
      mismatch_files_renamed: 0,
      mismatch_groups_skipped: 0,
      zero_byte_files_trashed: 0,
      empty_dirs_trashed: 0,
      remaining_duplicate_groups: Number.NaN,
      actions: null as unknown as DriveDedupeReport['actions'],
      errors: undefined as unknown as DriveDedupeReport['errors'],
    });

    const { result } = renderHook(
      () =>
        useDriveDedupe({
          initialDriveId: 'drv-1',
          activeJobs: [],
          onSwitchToDuplicatesTab: vi.fn(),
        }),
      { wrapper }
    );

    await act(async () => {
      await result.current.loadDuplicates('drv-1');
    });

    expect(result.current.duplicates).toEqual([]);
    expect(result.current.dupSummary?.total_duplicate_groups).toBe(0);
    expect(result.current.dupSummary?.duplicate_dir_groups).toBe(0);
    expect(result.current.dupSummary?.duplicate_file_mismatch_groups).toBe(2);
    expect(result.current.dupSummary?.standalone_zero_byte_files).toBe(0);
    expect(result.current.dupSummary?.empty_dirs).toBe(0);

    await act(async () => {
      await result.current.runDedupeAction(true);
    });

    expect(result.current.dedupeReport?.actions).toEqual([]);
    expect(result.current.dedupeReport?.errors).toEqual([]);
    expect(result.current.dedupeReport?.duration_ms).toBe(0);
    expect(result.current.dedupeReport?.dirs_merged).toBe(0);
    expect(result.current.dedupeReport?.remaining_duplicate_groups).toBe(0);
  });
});
