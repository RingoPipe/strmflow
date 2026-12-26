import type { ReactNode } from 'react';
import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { CloudNode } from '../../types/drives';
import { drivesApi } from '../../api/drives';
import { createDefaultOpenListConfig } from '../../types/drives';
import { makeAccount, makeDrive, makePool } from '../../test/fixtures';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useDriveTree, type UseDriveTreeParams } from './useDriveTree';
import { registerJobPollTrigger } from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';

function makeNode(overrides: Partial<CloudNode> = {}): CloudNode {
  return {
    id: 'folder-1',
    drive_id: 'drv-1',
    parent_id: 'drv-1',
    name: 'Movies',
    mime_type: 'application/vnd.google-apps.folder',
    is_dir: true,
    size: 0,
    md5_checksum: '',
    modified_time: 1700000000,
    ...overrides,
  };
}

function makeParams(overrides: Partial<UseDriveTreeParams> = {}): UseDriveTreeParams {
  return {
    drives: [makeDrive({ drive_id: 'drv-1', drive_name: 'Media Drive' })],
    accounts: [makeAccount({ id: 'acc-1', name: 'Primary OAuth' })],
    pools: [makePool({ id: 'pool-1', name: 'SA Pool' })],
    accountDriveRoles: [],
    activeJobs: [],
    jobsFetchedAt: Date.now(),
    onCreateTaskFromFolders: vi.fn(),
    ...overrides,
  };
}

function wrapper({ children }: { children: ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

describe('useDriveTree', () => {
  afterEach(() => {
    vi.restoreAllMocks();
    vi.useRealTimers();
  });

  it('initializes default controller state from drives and accounts', () => {
    const { result } = renderHook(() => useDriveTree(makeParams()), { wrapper });

    expect(result.current.subTab).toBe('list');
    expect(result.current.showAddModal).toBe(false);
    expect(result.current.showImportModal).toBe(false);
    expect(result.current.editDrive).toBeNull();
    expect(result.current.newDrive).toEqual({
      provider_type: 'google_drive',
      openlist_config: createDefaultOpenListConfig(),
      drive_id: '',
      account_id: 'acc-1',
      watch_account_id: '',
      drive_name: '',
      remark: '',
      is_team_drive: true,
    });
    expect(result.current.importForm).toEqual({
      sqlite_path: '',
      account_id: 'acc-1',
    });
    expect(result.current.browserDriveId).toBe('drv-1');
    expect(result.current.dupDriveId).toBe('drv-1');
    expect(result.current.selectedList).toEqual([]);
  });

  it('handles empty drives and accounts lists cleanly', () => {
    const { result } = renderHook(
      () => useDriveTree(makeParams({ drives: [], accounts: [], pools: [] })),
      { wrapper }
    );

    expect(result.current.newDrive.account_id).toBe('');
    expect(result.current.importForm.account_id).toBe('');
    expect(result.current.browserDriveId).toBe('');
    expect(result.current.dupDriveId).toBe('');
  });

  it('populates editDrive state via openEditDriveModal and normalizes concurrency mode', () => {
    const { result } = renderHook(() => useDriveTree(makeParams()), { wrapper });

    const manualDrive = makeDrive({
      drive_id: 'drv-manual',
      drive_name: 'Manual Drive',
      account_id: 'acc-1',
      watch_account_id: 'acc-2',
      pool_id: 'pool-1',
      pull_concurrency_mode: 'manual',
      pull_concurrency: 12,
      pull_stream_cap: 24,
      remark: 'Pinned streams',
    });

    act(() => {
      result.current.openEditDriveModal(manualDrive);
    });

    expect(result.current.editDrive).toEqual({
      original: manualDrive,
      provider_type: 'google_drive',
      openlist_config: createDefaultOpenListConfig(),
      account_id: 'acc-1',
      watch_account_id: 'acc-2',
      pool_id: 'pool-1',
      pull_concurrency_mode: 'manual',
      pull_concurrency: 12,
      pull_stream_cap: 24,
      drive_name: 'Manual Drive',
      remark: 'Pinned streams',
    });

    const autoDrive = makeDrive({
      drive_id: 'drv-auto',
      pull_concurrency_mode: undefined,
      pull_concurrency: undefined,
      pull_stream_cap: undefined,
      watch_account_id: undefined,
      pool_id: undefined,
    });

    act(() => {
      result.current.openEditDriveModal(autoDrive);
    });

    expect(result.current.editDrive).toMatchObject({
      watch_account_id: '',
      pool_id: '',
      pull_concurrency_mode: 'auto',
      pull_concurrency: 0,
      pull_stream_cap: 0,
    });
  });

  it('browses cloud tree, updates breadcrumbs, toggles folder selections for root and nested paths, and handles errors', async () => {
    const rootFolder = makeNode({ id: 'folder-movies', name: 'Movies' });
    const nestedFolder = makeNode({ id: 'folder-4k', parent_id: 'folder-movies', name: '4K' });
    const browseSpy = vi
      .spyOn(drivesApi, 'browseTree')
      .mockResolvedValueOnce({
        parent_id: 'drv-1',
        current_path: '/',
        items: [rootFolder],
      })
      .mockResolvedValueOnce({
        parent_id: 'folder-movies',
        current_path: '/Movies',
        items: [nestedFolder],
      })
      .mockRejectedValueOnce(new Error('拉取目录失败'));

    const drive = makeDrive({ drive_id: 'drv-1', drive_name: 'Media Drive' });

    const { result } = renderHook(() => useDriveTree(makeParams()), { wrapper });

    // Browse root -> switches to tree tab
    await act(async () => {
      await result.current.browseDrive(drive);
    });
    expect(result.current.subTab).toBe('tree');
    expect(result.current.currentPath).toBe('/');
    expect(result.current.breadcrumbs).toEqual([{ id: 'drv-1', name: 'Media Drive' }]);
    expect(result.current.treeItems).toEqual([rootFolder]);

    // Select and deselect folder at root
    act(() => {
      result.current.toggleSelectFolder(rootFolder);
    });
    expect(result.current.selectedList).toEqual([
      {
        cloud_path: '/Movies',
        cloud_folder_id: 'folder-movies',
        strm_sub_dir: 'Movies',
        local_mount_path: '',
      },
    ]);

    act(() => {
      result.current.toggleSelectFolder(rootFolder);
    });
    expect(result.current.selectedList).toEqual([]);

    // Drill into /Movies and select nested folder 4K
    await act(async () => {
      await result.current.browseDrive(drive, 'folder-movies', 'Movies');
    });
    expect(result.current.currentPath).toBe('/Movies');
    expect(result.current.breadcrumbs).toEqual([
      { id: 'drv-1', name: 'Media Drive' },
      { id: 'folder-movies', name: 'Movies' },
    ]);

    act(() => {
      result.current.toggleSelectFolder(nestedFolder);
    });
    expect(result.current.selectedList).toEqual([
      {
        cloud_path: '/Movies/4K',
        cloud_folder_id: 'folder-4k',
        strm_sub_dir: '4K',
        local_mount_path: '',
      },
    ]);

    // Error during browse surfaces via notify
    await act(async () => {
      await result.current.browseDrive(drive, 'folder-4k', '4K');
    });
    expect(browseSpy).toHaveBeenCalledTimes(3);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '拉取目录失败' })
    );
  });

  it('wires triggerJobPoll and scheduleJobPoll to onTriggerJobPoll', () => {
    vi.useFakeTimers();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);
    const { result } = renderHook(() => useDriveTree(makeParams()), {
      wrapper,
    });

    act(() => {
      result.current.triggerJobPoll();
    });
    expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);

    act(() => {
      result.current.scheduleJobPoll(250);
    });
    act(() => {
      vi.advanceTimersByTime(249);
    });
    expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(onTriggerJobPoll).toHaveBeenCalledTimes(2);
  });

  it('resets newDrive and importForm with the latest first account on open and close', () => {
    const firstAccount = makeAccount({ id: 'acc-1', name: 'First OAuth' });
    const secondAccount = makeAccount({ id: 'acc-2', name: 'Second OAuth' });

    const { result, rerender } = renderHook(
      ({ accounts }) => useDriveTree(makeParams({ accounts })),
      {
        wrapper,
        initialProps: { accounts: [firstAccount] },
      }
    );

    act(() => {
      result.current.openAddDriveModal();
      result.current.setNewDrive({
        ...result.current.newDrive,
        drive_id: '0AStaleDrive',
        account_id: 'acc-1',
        watch_account_id: 'acc-1',
        drive_name: 'Stale Name',
        remark: 'Stale Note',
        is_team_drive: false,
      });
      result.current.openImportBenchDbModal();
      result.current.setImportForm({
        sqlite_path: '/tmp/stale.db',
        account_id: 'acc-1',
      });
    });

    rerender({ accounts: [secondAccount] });

    act(() => {
      result.current.closeAddDriveModal();
      result.current.closeImportBenchDbModal();
    });
    expect(result.current.showAddModal).toBe(false);
    expect(result.current.showImportModal).toBe(false);
    expect(result.current.newDrive).toEqual({
      provider_type: 'google_drive',
      openlist_config: createDefaultOpenListConfig(),
      drive_id: '',
      account_id: 'acc-2',
      watch_account_id: '',
      drive_name: '',
      remark: '',
      is_team_drive: true,
    });
    expect(result.current.importForm).toEqual({
      sqlite_path: '',
      account_id: 'acc-2',
    });

    act(() => {
      result.current.setNewDrive((prev) => ({ ...prev, drive_id: '0ALeaked' }));
      result.current.setImportForm((prev) => ({ ...prev, sqlite_path: '/tmp/leaked.db' }));
      result.current.openAddDriveModal();
      result.current.openImportBenchDbModal();
    });
    expect(result.current.showAddModal).toBe(true);
    expect(result.current.showImportModal).toBe(true);
    expect(result.current.newDrive.drive_id).toBe('');
    expect(result.current.newDrive.account_id).toBe('acc-2');
    expect(result.current.importForm.sqlite_path).toBe('');
    expect(result.current.importForm.account_id).toBe('acc-2');
  });
});
