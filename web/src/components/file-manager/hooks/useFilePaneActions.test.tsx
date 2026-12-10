import type React from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types';
import { fileManagerApi } from '../../../api/filemanager';
import { ConfirmProvider } from '../../UiPrimitives';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import { useFilePaneActions } from './useFilePaneActions';

const localMedium = makeMedium({
  id: 'local:/data/strm',
  medium: 'local',
  drive_id: '',
  label: '本地 STRM',
  root_path: '/data/strm',
  removable: true,
});

const gdriveMedium = makeMedium({
  id: 'gdrive:drv-1',
  medium: 'gdrive',
  group: 'gdrive',
  drive_id: 'drv-1',
  label: 'Media Drive',
  root_path: '/',
});

const sampleListing: FmListResp = {
  medium: 'local',
  drive_id: '',
  current_path: '/data/strm/Movies',
  current_id: '/data/strm/Movies',
  source: 'local',
  read_only: false,
  breadcrumbs: [{ name: 'Movies', path: '/data/strm/Movies', id: '/data/strm/Movies' }],
  entries: [],
};

const item1 = makeFmEntry({ id: 'i1', name: 'One.mkv', path: '/data/strm/Movies/One.mkv' });
const item2 = makeFmEntry({ id: 'i2', name: 'Two.mkv', path: '/data/strm/Movies/Two.mkv' });

function wrapper({ children }: { children: React.ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

function makeFormEvent() {
  return { preventDefault: vi.fn() } as unknown as React.FormEvent;
}

function setupActions(
  overrides: Partial<{
    activeMedium: FmStorageMedium | null;
    listing: FmListResp | null;
    selectedItems: FmEntry[];
    mkdirName: string;
    renameTarget: FmEntry | null;
    renameDraft: string;
  }> = {}
) {
  const setMkdirName = vi.fn();
  const setMkdirBusy = vi.fn();
  const setShowMkdir = vi.fn();
  const setRenameTarget = vi.fn();
  const setRenameBusy = vi.fn();
  const setBusyAction = vi.fn();
  const refreshCurrent = vi.fn().mockResolvedValue(undefined);
  const onAnyPaneShouldReload = vi.fn();
  const onMediaChanged = vi.fn().mockResolvedValue(undefined);
  const notify = vi.fn();

  const hook = renderHook(
    () =>
      useFilePaneActions({
        activeMedium: localMedium,
        listing: sampleListing,
        selectedItems: [item1, item2],
        mkdirName: '  NewFolder  ',
        setMkdirName,
        setMkdirBusy,
        setShowMkdir,
        renameTarget: item1,
        renameDraft: '  Renamed.mkv  ',
        setRenameTarget,
        setRenameBusy,
        setBusyAction,
        refreshCurrent,
        onAnyPaneShouldReload,
        onMediaChanged,
        notify,
        ...overrides,
      }),
    { wrapper }
  );

  return {
    ...hook,
    setMkdirName,
    setMkdirBusy,
    setShowMkdir,
    setRenameTarget,
    setRenameBusy,
    setBusyAction,
    refreshCurrent,
    onAnyPaneShouldReload,
    onMediaChanged,
    notify,
  };
}

describe('useFilePaneActions', () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it('creates directories via handleMkdir and handles blank input and API failures', async () => {
    const mkdirSpy = vi
      .spyOn(fileManagerApi, 'fmMkdir')
      .mockResolvedValueOnce(makeFmEntry({ id: 'new-dir', name: 'Action', is_dir: true }))
      .mockRejectedValueOnce(new Error('already exists'));

    const blank = setupActions({ mkdirName: '   ' });
    await act(async () => {
      await blank.result.current.handleMkdir(makeFormEvent());
    });
    expect(mkdirSpy).not.toHaveBeenCalled();
    blank.unmount();

    const ok = setupActions({ mkdirName: '  Action  ' });
    await act(async () => {
      await ok.result.current.handleMkdir(makeFormEvent());
    });
    expect(mkdirSpy).toHaveBeenCalledWith({
      medium: 'local',
      drive_id: '',
      parent_path: '/data/strm/Movies',
      parent_id: '/data/strm/Movies',
      name: 'Action',
    });
    expect(ok.notify).toHaveBeenCalledWith('success', '已新建文件夹「Action」');
    expect(ok.setMkdirName).toHaveBeenCalledWith('');
    expect(ok.setShowMkdir).toHaveBeenCalledWith(false);
    expect(ok.refreshCurrent).toHaveBeenCalledWith(false);
    expect(ok.setMkdirBusy).toHaveBeenLastCalledWith(false);

    // Error case
    await act(async () => {
      await ok.result.current.handleMkdir(makeFormEvent());
    });
    expect(ok.notify).toHaveBeenCalledWith('error', 'already exists');
    expect(ok.setMkdirBusy).toHaveBeenLastCalledWith(false);
  });

  it('renames a single item via handleSingleRename and surfaces errors', async () => {
    const renameSpy = vi
      .spyOn(fileManagerApi, 'fmRename')
      .mockResolvedValueOnce({ ok: true })
      .mockRejectedValueOnce(new Error('invalid name'));

    const { result, setRenameTarget, setRenameBusy, refreshCurrent, notify } = setupActions();

    await act(async () => {
      await result.current.handleSingleRename(makeFormEvent());
    });

    expect(renameSpy).toHaveBeenCalledWith({
      medium: 'local',
      drive_id: '',
      item_id: 'i1',
      new_name: 'Renamed.mkv',
    });
    expect(notify).toHaveBeenCalledWith('success', '已重命名为「Renamed.mkv」');
    expect(setRenameTarget).toHaveBeenCalledWith(null);
    expect(refreshCurrent).toHaveBeenCalledWith(false);
    expect(setRenameBusy).toHaveBeenLastCalledWith(false);

    await act(async () => {
      await result.current.handleSingleRename(makeFormEvent());
    });
    expect(notify).toHaveBeenCalledWith('error', 'invalid name');
  });

  it('gates handleDelete behind confirmation dialog and reports success, partial failure, and trash wording for GDrive', async () => {
    const user = userEvent.setup();
    const deleteSpy = vi
      .spyOn(fileManagerApi, 'fmDelete')
      .mockResolvedValueOnce({ succeeded: 2, failed: 0, errors: [], messages: [] })
      .mockResolvedValueOnce({ succeeded: 1, failed: 1, errors: ['locked'], messages: [] });

    const local = setupActions({ activeMedium: localMedium });

    // Cancel delete -> API is not invoked
    let cancelPromise!: Promise<void>;
    act(() => {
      cancelPromise = local.result.current.handleDelete([item1, item2]);
    });
    expect(await screen.findByText('永久删除确认')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));
    await cancelPromise;
    expect(deleteSpy).not.toHaveBeenCalled();

    // Confirm local delete -> full success
    let confirmPromise!: Promise<void>;
    act(() => {
      confirmPromise = local.result.current.handleDelete([item1, item2]);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await confirmPromise;

    expect(deleteSpy).toHaveBeenCalledWith({
      medium: 'local',
      drive_id: '',
      item_ids: ['i1', 'i2'],
    });
    expect(local.notify).toHaveBeenCalledWith('success', '已删除 2 个项目');
    expect(local.refreshCurrent).toHaveBeenCalledWith(false);
    expect(local.setBusyAction).toHaveBeenLastCalledWith(false);
    local.unmount();

    // GDrive delete with partial failure
    const gd = setupActions({ activeMedium: gdriveMedium });
    let gdPromise!: Promise<void>;
    act(() => {
      gdPromise = gd.result.current.handleDelete([item1, item2]);
    });
    expect(await screen.findByText(/移入 Google Drive 回收站/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '移入回收站' }));
    await gdPromise;

    expect(gd.notify).toHaveBeenCalledWith('error', '删除完成：成功 1，失败 1（locked）');
  });

  it('executes copy and move transfers, handles partial failures and thrown errors, and triggers pane reload', async () => {
    const copySpy = vi
      .spyOn(fileManagerApi, 'fmCopy')
      .mockResolvedValueOnce({ succeeded: 2, failed: 0, errors: [], messages: [] })
      .mockResolvedValueOnce({ succeeded: 1, failed: 1, errors: ['quota exceeded'], messages: [] });
    const moveSpy = vi
      .spyOn(fileManagerApi, 'fmMove')
      .mockResolvedValueOnce({ succeeded: 2, failed: 0, errors: [], messages: [] })
      .mockRejectedValueOnce(new Error('network down'));

    const { result, onAnyPaneShouldReload, notify, setBusyAction } = setupActions();
    const target = { medium: 'gdrive', drive_id: 'drv-1', path: '/Archive', folder_id: 'f-arch' };

    // Copy selected items -> success
    await act(async () => {
      await result.current.handleTransferSelectedTo('copy', target);
    });
    expect(copySpy).toHaveBeenCalledWith({
      src_medium: 'local',
      src_drive_id: '',
      item_ids: ['i1', 'i2'],
      dst_medium: 'gdrive',
      dst_drive_id: 'drv-1',
      dst_path: '/Archive',
      dst_folder_id: 'f-arch',
    });
    expect(notify).toHaveBeenCalledWith('success', '已复制 2 个项目');
    expect(onAnyPaneShouldReload).toHaveBeenCalledTimes(1);

    // Copy partial failure
    await act(async () => {
      await result.current.handleTransferSelectedTo('copy', target);
    });
    expect(notify).toHaveBeenCalledWith('error', '复制完成：成功 1，失败 1（quota exceeded）');

    // Move success
    await act(async () => {
      await result.current.handleTransferSelectedTo('move', target);
    });
    expect(moveSpy).toHaveBeenCalledTimes(1);
    expect(notify).toHaveBeenCalledWith('success', '已移动 2 个项目');

    // Move thrown error
    await act(async () => {
      await result.current.handleTransferSelectedTo('move', target);
    });
    expect(notify).toHaveBeenCalledWith('error', 'network down');
    expect(setBusyAction).toHaveBeenLastCalledWith(false);
  });

  it('handles notifyRefresh path priority, custom root removal confirmation, and copyPath clipboard feedback', async () => {
    const user = userEvent.setup();
    const notifySpy = vi
      .spyOn(fileManagerApi, 'fmNotifyRefresh')
      .mockResolvedValue({ succeeded: 1, failed: 0, errors: [], messages: ['已触发 Emby 刷新'] });
    const deleteRootSpy = vi.spyOn(fileManagerApi, 'fmDeleteRoot').mockResolvedValue({ ok: true });

    const { result, notify, onMediaChanged } = setupActions();

    // Uses selectedItems paths by default
    await act(async () => {
      await result.current.handleNotifyRefresh(false, true);
    });
    expect(notifySpy).toHaveBeenCalledWith({
      medium: 'local',
      drive_id: '',
      paths: [item1.path, item2.path],
      refresh_rclone: false,
      refresh_emby: true,
    });
    expect(notify).toHaveBeenCalledWith('success', '已触发 Emby 刷新');

    // Override paths take precedence
    await act(async () => {
      await result.current.handleNotifyRefresh(true, false, ['/override']);
    });
    expect(notifySpy).toHaveBeenLastCalledWith(
      expect.objectContaining({ paths: ['/override'], refresh_rclone: true, refresh_emby: false })
    );

    // Remove custom root confirms via dialog
    let removePromise!: Promise<void>;
    act(() => {
      removePromise = result.current.handleRemoveCustomRoot();
    });
    await user.click(await screen.findByRole('button', { name: '确认移除' }));
    await removePromise;
    await waitFor(() => {
      expect(deleteRootSpy).toHaveBeenCalledWith('local:/data/strm');
      expect(onMediaChanged).toHaveBeenCalledTimes(1);
    });

    // Copy path success & failure (re-attach clipboard stub after userEvent.setup())
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });
    await act(async () => {
      await result.current.handleCopyPath('/data/strm/Movies');
    });
    expect(writeText).toHaveBeenCalledWith('/data/strm/Movies');
    expect(notify).toHaveBeenCalledWith('info', '已复制路径：/data/strm/Movies');

    writeText.mockRejectedValueOnce(new Error('denied'));
    await act(async () => {
      await result.current.handleCopyPath('/data/strm/Fail');
    });
    expect(notify).toHaveBeenCalledWith('error', '复制路径失败：/data/strm/Fail');
  });
});
