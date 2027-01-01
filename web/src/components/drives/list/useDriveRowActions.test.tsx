import type React from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../../types/common';
import { installFetchRouter, jsonResponse, makeDrive } from '../../../test/fixtures';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import type { DriveTreeController } from '../useDriveTree';
import type { PendingDriveJob } from './driveListTypes';
import { useDriveRowActions } from './useDriveRowActions';
import { resetAppDomainsStore, setAppDomainsStateForTest } from '../../../stores/appDomainsStore';
import { makeTask } from '../../../test/fixtures';

function wrapper({ children }: { children: React.ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

function makeCtrl(overrides: Partial<DriveTreeController> = {}) {
  let pendingState: Record<string, PendingDriveJob> = {};
  const setPendingJobs = vi.fn((updater: React.SetStateAction<Record<string, PendingDriveJob>>) => {
    pendingState = typeof updater === 'function' ? updater(pendingState) : updater;
  });

  const ctrl = {
    onRefreshAll: vi.fn().mockResolvedValue(undefined),
    triggerJobPoll: vi.fn(),
    scheduleJobPoll: vi.fn(),
    notify: vi.fn(),
    setPendingJobs,
    setSelectedMap: vi.fn(),
    openEditDriveModal: vi.fn(),
    browseDrive: vi.fn().mockResolvedValue(undefined),
    loadDuplicates: vi.fn(),
    controlDriveJob: vi.fn().mockResolvedValue(undefined),
    ...overrides,
  } as unknown as DriveTreeController;

  return {
    ctrl,
    getPendingState: () => pendingState,
  };
}

describe('useDriveRowActions', () => {
  it('forwards browse, duplicates, edit, and controlJob handlers cleanly', () => {
    const { ctrl } = makeCtrl();
    const drive = makeDrive({ drive_id: 'drv-1' });
    const job = { id: 'job-1' } as ActiveJob;

    const { result } = renderHook(() => useDriveRowActions(ctrl), { wrapper });

    result.current.onBrowse(drive);
    expect(ctrl.setSelectedMap).toHaveBeenCalledWith({});
    expect(ctrl.browseDrive).toHaveBeenCalledWith(drive);

    result.current.onLoadDuplicates('drv-1');
    expect(ctrl.loadDuplicates).toHaveBeenCalledWith('drv-1');

    result.current.onEditDrive(drive);
    expect(ctrl.openEditDriveModal).toHaveBeenCalledWith(drive);

    void result.current.onControlJob(job, 'pause');
    expect(ctrl.controlDriveJob).toHaveBeenCalledWith(job, 'pause');
  });

  it('handles incremental sync success and failure with pending state cleanup and poll triggers', async () => {
    const drive = makeDrive({ drive_id: 'drv-1' });
    let shouldFail = false;

    const calls = installFetchRouter({
      'POST /api/drives/drv-1/incremental': () =>
        shouldFail
          ? jsonResponse({ error: '增量拉取失败' }, 500)
          : [{ task_id: 't-1' }, { task_id: 't-2' }],
    });

    const { ctrl, getPendingState } = makeCtrl();
    const { result } = renderHook(() => useDriveRowActions(ctrl), { wrapper });

    await act(async () => {
      await result.current.onIncrementalSync(drive);
    });

    expect(calls[0]).toMatchObject({
      method: 'POST',
      url: '/api/drives/drv-1/incremental?dry_run=false',
    });
    expect(ctrl.scheduleJobPoll).toHaveBeenCalledWith(150);
    expect(ctrl.notify).toHaveBeenCalledWith('success', '增量完成，触发 2 个任务');
    expect(ctrl.onRefreshAll).toHaveBeenCalledWith(['tasks', 'approvals']);
    expect(ctrl.triggerJobPoll).toHaveBeenCalledTimes(1);
    expect(getPendingState()).toEqual({});

    shouldFail = true;
    await act(async () => {
      await result.current.onIncrementalSync(drive);
    });

    expect(ctrl.notify).toHaveBeenCalledWith('error', '增量拉取失败');
    expect(ctrl.triggerJobPoll).toHaveBeenCalledTimes(2);
    expect(getPendingState()).toEqual({});
  });

  it('confirms before full tree pull and handles decline, success, and error', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' });
    let shouldFail = false;

    const calls = installFetchRouter({
      'POST /api/drives/drv-1/pull-tree': () =>
        shouldFail
          ? jsonResponse({ error: '拉取启动失败' }, 500)
          : { started: true, message: '已提交全量拉取任务' },
    });

    const { ctrl, getPendingState } = makeCtrl();
    const { result } = renderHook(() => useDriveRowActions(ctrl), { wrapper });

    // Decline confirmation -> no API call
    let pullPromise!: Promise<void>;
    act(() => {
      pullPromise = result.current.onFullTreePull(drive);
    });
    expect(await screen.findByText('全量拉取目录树')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await pullPromise;
    });
    expect(calls).toHaveLength(0);

    // Confirm -> success keeps pending state until poll updates
    act(() => {
      pullPromise = result.current.onFullTreePull(drive);
    });
    await user.click(await screen.findByRole('button', { name: '确认拉取' }));
    await act(async () => {
      await pullPromise;
    });

    expect(calls).toHaveLength(1);
    expect(ctrl.notify).toHaveBeenCalledWith('info', '已提交全量拉取任务');
    expect(ctrl.scheduleJobPoll).toHaveBeenCalledWith(150, 800);
    expect(getPendingState()['drv-1']?.label).toBe('全量拉取目录树');

    // Confirm -> error clears pending state and notifies error
    shouldFail = true;
    act(() => {
      pullPromise = result.current.onFullTreePull(drive);
    });
    await user.click(await screen.findByRole('button', { name: '确认拉取' }));
    await act(async () => {
      await pullPromise;
    });

    expect(ctrl.notify).toHaveBeenCalledWith('error', '拉取启动失败');
    expect(getPendingState()).toEqual({});
  });

  it('registers, stops, and handles errors when toggling Push watch', async () => {
    const drive = makeDrive({ drive_id: 'drv-1' });
    let failStop = false;

    const calls = installFetchRouter({
      'POST /api/drives/drv-1/watch': () => drive,
      'DELETE /api/drives/drv-1/watch': () =>
        failStop ? jsonResponse({ error: '停用 Push 失败' }, 500) : drive,
    });

    const { ctrl } = makeCtrl();
    const { result } = renderHook(() => useDriveRowActions(ctrl), { wrapper });

    await act(async () => {
      await result.current.onToggleWatch(drive, false);
    });
    expect(calls[0]).toMatchObject({ method: 'POST', url: '/api/drives/drv-1/watch' });
    expect(ctrl.notify).toHaveBeenCalledWith('success', '已注册 Push');
    expect(ctrl.onRefreshAll).toHaveBeenCalledTimes(1);

    await act(async () => {
      await result.current.onToggleWatch(drive, true);
    });
    expect(calls[1]).toMatchObject({ method: 'DELETE', url: '/api/drives/drv-1/watch' });
    expect(ctrl.notify).toHaveBeenCalledWith('info', '已停用 Push');
    expect(ctrl.onRefreshAll).toHaveBeenCalledTimes(2);

    failStop = true;
    await act(async () => {
      await result.current.onToggleWatch(drive, true);
    });
    expect(ctrl.notify).toHaveBeenCalledWith('error', '停用 Push 失败');
    expect(ctrl.onRefreshAll).toHaveBeenCalledTimes(2);
  });

  it('confirms before deleting a drive and refreshes accounts on confirm', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Movies Drive' });

    const calls = installFetchRouter({
      'DELETE /api/drives/drv-1': () => ({ ok: true }),
    });

    const { ctrl } = makeCtrl();
    const { result } = renderHook(() => useDriveRowActions(ctrl), { wrapper });

    // Decline deletion
    let deletePromise!: Promise<void>;
    act(() => {
      deletePromise = result.current.onDeleteDrive(drive);
    });
    expect(await screen.findByText('移除网盘')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await act(async () => {
      await deletePromise;
    });
    expect(calls).toHaveLength(0);

    // Confirm deletion
    act(() => {
      deletePromise = result.current.onDeleteDrive(drive);
    });
    await user.click(await screen.findByRole('button', { name: '确认移除' }));
    await act(async () => {
      await deletePromise;
    });

    await waitFor(() => {
      expect(calls).toHaveLength(1);
    });
    expect(calls[0]).toMatchObject({ method: 'DELETE', url: '/api/drives/drv-1' });
    expect(ctrl.onRefreshAll).toHaveBeenCalledWith(['accounts']);

    // Delete failure notifies error toast
    installFetchRouter({
      'DELETE /api/drives/drv-1': () => jsonResponse({ error: '移除网盘失败' }, 500),
    });
    act(() => {
      deletePromise = result.current.onDeleteDrive(drive);
    });
    await user.click(await screen.findByRole('button', { name: '确认移除' }));
    await act(async () => {
      await deletePromise;
    });
    expect(ctrl.notify).toHaveBeenCalledWith('error', '移除网盘失败');
  });

  it('warns about cascade-deleted bound sync tasks when deleting a drive and refreshes tasks/approvals', async () => {
    const user = userEvent.setup();
    const drive = makeDrive({ drive_id: 'drv-bound', drive_name: 'Old Shared Drive' });
    setAppDomainsStateForTest({
      tasks: [
        makeTask({ id: 't-1', name: 'Drama', drive_id: 'drv-bound' }),
        makeTask({ id: 't-2', name: 'Anime', drive_id: 'drv-bound' }),
        makeTask({ id: 't-other', name: 'Other', drive_id: 'drv-other' }),
      ],
    });
    const calls = installFetchRouter({
      'DELETE /api/drives/drv-bound': () => ({
        ok: true,
        deleted_task_count: 2,
        deleted_task_names: ['Drama', 'Anime'],
      }),
    });

    const { ctrl } = makeCtrl();
    const { result } = renderHook(() => useDriveRowActions(ctrl), { wrapper });

    try {
      let deletePromise!: Promise<void>;
      act(() => {
        deletePromise = result.current.onDeleteDrive(drive);
      });
      expect(await screen.findByText(/永久删除绑定的 2 个同步任务/)).toBeInTheDocument();
      expect(screen.getByText(/「Drama」、「Anime」/)).toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: '确认移除网盘与任务' }));
      await act(async () => {
        await deletePromise;
      });
      expect(calls).toHaveLength(1);
      expect(ctrl.onRefreshAll).toHaveBeenCalledWith(['accounts', 'tasks', 'approvals']);
    } finally {
      resetAppDomainsStore();
    }
  });

  it('prevents duplicate concurrent row actions and guards setPendingJobs after unmount', async () => {
    const drive = makeDrive({ drive_id: 'drv-race', drive_name: 'Race Drive' });
    let resolveInc!: (value: Response) => void;
    let resolveWatch!: (value: Response) => void;

    const calls = installFetchRouter({
      'POST /api/drives/drv-race/incremental': () =>
        new Promise<Response>((resolve) => {
          resolveInc = resolve;
        }),
      'POST /api/drives/drv-race/watch': () =>
        new Promise<Response>((resolve) => {
          resolveWatch = resolve;
        }),
    });

    const { ctrl } = makeCtrl();
    const { result, unmount } = renderHook(() => useDriveRowActions(ctrl), { wrapper });

    let inc1!: Promise<void>;
    let inc2!: Promise<void>;
    let watch1!: Promise<void>;
    let watch2!: Promise<void>;
    act(() => {
      inc1 = result.current.onIncrementalSync(drive);
      inc2 = result.current.onIncrementalSync(drive);
      watch1 = result.current.onToggleWatch(drive, false);
      watch2 = result.current.onToggleWatch(drive, false);
    });

    expect(calls.filter((c) => c.url.includes('/incremental'))).toHaveLength(1);
    expect(calls.filter((c) => c.url.includes('/watch'))).toHaveLength(1);

    // Unmount before incremental finishes -> finally should not call setPendingJobs again
    const pendingCallsBeforeUnmount = (ctrl.setPendingJobs as ReturnType<typeof vi.fn>).mock.calls
      .length;
    unmount();

    resolveInc(jsonResponse([]));
    resolveWatch(jsonResponse(drive));
    await act(async () => {
      await Promise.all([inc1, inc2, watch1, watch2]);
    });

    expect(ctrl.setPendingJobs).toHaveBeenCalledTimes(pendingCallsBeforeUnmount);
  });

  it('preserves newer pending job entries on cleanup and handles non-array incremental payloads', async () => {
    const drive = makeDrive({ drive_id: 'drv-token' });
    let resolveInc!: (value: Response) => void;

    installFetchRouter({
      'POST /api/drives/drv-token/incremental': () =>
        new Promise<Response>((resolve) => {
          resolveInc = resolve;
        }),
    });

    const { ctrl, getPendingState } = makeCtrl();
    const { result } = renderHook(() => useDriveRowActions(ctrl), { wrapper });

    let incPromise!: Promise<void>;
    act(() => {
      incPromise = result.current.onIncrementalSync(drive);
    });

    const newerEntry = { label: '全量拉取目录树', startedAt: Date.now() + 5000 };
    act(() => {
      ctrl.setPendingJobs((prev) => ({ ...prev, [drive.drive_id]: newerEntry }));
    });

    resolveInc(jsonResponse({ unexpected: true }));
    await act(async () => {
      await incPromise;
    });

    expect(ctrl.notify).toHaveBeenCalledWith('success', '增量完成，触发 0 个任务');
    expect(getPendingState()[drive.drive_id]).toEqual(newerEntry);
  });
});
