import type React from 'react';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types/filemanager';
import { fileManagerApi } from '../../../api/filemanager';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import { useFilePaneActions } from './useFilePaneActions';
import { getToasts } from '../../../stores/toastStore';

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
  const onAnyPaneShouldReload = vi.fn();
  const onMediaChanged = vi.fn().mockResolvedValue(undefined);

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
        onAnyPaneShouldReload,
        onMediaChanged,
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
    onAnyPaneShouldReload,
    onMediaChanged,
  };
}

describe('useFilePaneActions', () => {
  afterEach(() => {
    vi.useRealTimers();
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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已新建文件夹「Action」' })
    );
    expect(ok.setMkdirName).toHaveBeenCalledWith('');
    expect(ok.setShowMkdir).toHaveBeenCalledWith(false);
    expect(ok.onAnyPaneShouldReload).toHaveBeenCalledTimes(1);
    expect(ok.setMkdirBusy).toHaveBeenLastCalledWith(false);

    // Error case
    await act(async () => {
      await ok.result.current.handleMkdir(makeFormEvent());
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'already exists' })
    );
    expect(ok.setMkdirBusy).toHaveBeenLastCalledWith(false);
  });

  it('renames a single item via handleSingleRename and surfaces errors', async () => {
    const renameSpy = vi
      .spyOn(fileManagerApi, 'fmRename')
      .mockResolvedValueOnce({ ok: true })
      .mockRejectedValueOnce(new Error('invalid name'));

    const { result, setRenameTarget, setRenameBusy, onAnyPaneShouldReload } = setupActions();

    await act(async () => {
      await result.current.handleSingleRename(makeFormEvent());
    });

    expect(renameSpy).toHaveBeenCalledWith({
      medium: 'local',
      drive_id: '',
      item_id: 'i1',
      new_name: 'Renamed.mkv',
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已重命名为「Renamed.mkv」' })
    );
    expect(setRenameTarget).toHaveBeenCalledWith(null);
    expect(onAnyPaneShouldReload).toHaveBeenCalledTimes(1);
    expect(setRenameBusy).toHaveBeenLastCalledWith(false);

    await act(async () => {
      await result.current.handleSingleRename(makeFormEvent());
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'invalid name' })
    );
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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已删除 2 个项目' })
    );
    expect(local.onAnyPaneShouldReload).toHaveBeenCalledTimes(1);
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

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '删除完成：成功 1，失败 1（locked）' })
    );
    expect(gd.onAnyPaneShouldReload).toHaveBeenCalledTimes(1);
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

    const { result, onAnyPaneShouldReload, setBusyAction } = setupActions();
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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已复制 2 个项目' })
    );
    expect(onAnyPaneShouldReload).toHaveBeenCalledTimes(1);

    // Copy partial failure
    await act(async () => {
      await result.current.handleTransferSelectedTo('copy', target);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '复制完成：成功 1，失败 1（quota exceeded）' })
    );

    // Move success
    await act(async () => {
      await result.current.handleTransferSelectedTo('move', target);
    });
    expect(moveSpy).toHaveBeenCalledTimes(1);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已移动 2 个项目' })
    );

    // Move thrown error
    await act(async () => {
      await result.current.handleTransferSelectedTo('move', target);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'network down' })
    );
    expect(setBusyAction).toHaveBeenLastCalledWith(false);
  });

  it('handles notifyRefresh path priority, custom root removal confirmation, and copyPath clipboard feedback', async () => {
    const user = userEvent.setup();
    const notifySpy = vi
      .spyOn(fileManagerApi, 'fmNotifyRefresh')
      .mockResolvedValue({ succeeded: 1, failed: 0, errors: [], messages: ['已触发 Emby 刷新'] });
    const deleteRootSpy = vi.spyOn(fileManagerApi, 'fmDeleteRoot').mockResolvedValue({ ok: true });

    const { result, onMediaChanged } = setupActions();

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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '已触发 Emby 刷新' })
    );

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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已复制路径：/data/strm/Movies' })
    );

    writeText.mockRejectedValueOnce(new Error('denied'));
    await act(async () => {
      await result.current.handleCopyPath('/data/strm/Fail');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '复制路径失败：/data/strm/Fail' })
    );
  });

  it('guards handleDownloadArchive and handleDownloadDirect when activeMedium is null or items are empty', async () => {
    const prepareSpy = vi.spyOn(fileManagerApi, 'fmPrepareArchive');
    const downloadUrlSpy = vi.spyOn(fileManagerApi, 'fmDownloadUrl');
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});

    const noMedium = setupActions({ activeMedium: null });
    await act(async () => {
      await noMedium.result.current.handleDownloadArchive([item1]);
      await noMedium.result.current.handleDownloadDirect([item1]);
    });
    expect(prepareSpy).not.toHaveBeenCalled();
    expect(downloadUrlSpy).not.toHaveBeenCalled();
    expect(clickSpy).not.toHaveBeenCalled();
    expect(noMedium.setBusyAction).not.toHaveBeenCalled();
    expect(getToasts()).toHaveLength(0);
    noMedium.unmount();

    const emptyItems = setupActions({ activeMedium: localMedium });
    await act(async () => {
      await emptyItems.result.current.handleDownloadArchive([]);
      await emptyItems.result.current.handleDownloadDirect([]);
    });
    expect(prepareSpy).not.toHaveBeenCalled();
    expect(downloadUrlSpy).not.toHaveBeenCalled();
    expect(clickSpy).not.toHaveBeenCalled();
    expect(emptyItems.setBusyAction).not.toHaveBeenCalled();
    expect(getToasts()).toHaveLength(0);
  });

  it('prepares archive downloads with zip_store default, triggers and cleans up hidden anchor, and resets busy state on error', async () => {
    vi.useFakeTimers();
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    const prepareSpy = vi
      .spyOn(fileManagerApi, 'fmPrepareArchive')
      .mockResolvedValueOnce({
        token: 'tok-1',
        download_url: '/api/fm/download-archive/tok-1',
        filename: 'Movies.zip',
        format: 'zip_store',
        file_count: 2,
        total_bytes: 2048,
      })
      .mockRejectedValueOnce(new Error('archive failed'));

    const { result, setBusyAction } = setupActions({ activeMedium: gdriveMedium });

    await act(async () => {
      await result.current.handleDownloadArchive([item1, item2]);
    });

    expect(prepareSpy).toHaveBeenCalledWith({
      medium: 'gdrive',
      drive_id: 'drv-1',
      item_ids: ['i1', 'i2'],
      format: 'zip_store',
    });
    expect(setBusyAction).toHaveBeenNthCalledWith(1, true);
    expect(setBusyAction).toHaveBeenLastCalledWith(false);
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '开始打包下载「Movies.zip」（共 2 个文件）',
      })
    );
    expect(clickSpy).toHaveBeenCalledTimes(1);

    const anchor = document.body.querySelector('a[download="Movies.zip"]') as HTMLAnchorElement;
    expect(anchor).not.toBeNull();
    expect(anchor.getAttribute('href')).toBe('/api/fm/download-archive/tok-1');
    expect(anchor.rel).toBe('noopener');
    expect(anchor.style.display).toBe('none');

    act(() => {
      vi.advanceTimersByTime(999);
    });
    expect(document.body.contains(anchor)).toBe(true);

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(document.body.contains(anchor)).toBe(false);

    await act(async () => {
      await result.current.handleDownloadArchive([item1], 'tar_gz');
    });

    expect(prepareSpy).toHaveBeenLastCalledWith({
      medium: 'gdrive',
      drive_id: 'drv-1',
      item_ids: ['i1'],
      format: 'tar_gz',
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: 'archive failed' })
    );
    expect(setBusyAction).toHaveBeenLastCalledWith(false);
    expect(clickSpy).toHaveBeenCalledTimes(1);
  });

  it('handles direct single-file downloads immediately and staggers 2-5 file downloads with unmount timer cleanup', async () => {
    vi.useFakeTimers();
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    const downloadUrlSpy = vi.spyOn(fileManagerApi, 'fmDownloadUrl');

    const single = setupActions({ activeMedium: localMedium });
    await act(async () => {
      await single.result.current.handleDownloadDirect([item1]);
    });

    expect(downloadUrlSpy).toHaveBeenCalledWith({
      medium: 'local',
      drive_id: '',
      item_id: 'i1',
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '开始下载「One.mkv」' })
    );
    expect(clickSpy).toHaveBeenCalledTimes(1);

    const singleAnchor = document.body.querySelector('a[download="One.mkv"]') as HTMLAnchorElement;
    expect(singleAnchor).not.toBeNull();
    expect(singleAnchor.getAttribute('href')).toBe('/api/fm/download?medium=local&item_id=i1');
    expect(singleAnchor.rel).toBe('noopener');
    expect(singleAnchor.style.display).toBe('none');

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(document.body.contains(singleAnchor)).toBe(false);
    single.unmount();

    const item3 = makeFmEntry({ id: 'i3', name: 'Three.mkv', path: '/data/strm/Movies/Three.mkv' });
    const staggered = setupActions({ activeMedium: localMedium });
    await act(async () => {
      await staggered.result.current.handleDownloadDirect([item1, item2, item3]);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'info', text: '已发起 3 个文件的直接下载' })
    );
    expect(clickSpy).toHaveBeenCalledTimes(1);

    act(() => {
      vi.advanceTimersByTime(0);
    });
    expect(clickSpy).toHaveBeenCalledTimes(2);
    expect(document.body.querySelector('a[download="One.mkv"]')).not.toBeNull();

    act(() => {
      vi.advanceTimersByTime(220);
    });
    expect(clickSpy).toHaveBeenCalledTimes(3);
    expect(document.body.querySelector('a[download="Two.mkv"]')).not.toBeNull();

    act(() => {
      vi.advanceTimersByTime(220);
    });
    expect(clickSpy).toHaveBeenCalledTimes(4);
    expect(document.body.querySelector('a[download="Three.mkv"]')).not.toBeNull();

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(document.body.querySelectorAll('a')).toHaveLength(0);
    staggered.unmount();

    const cleanupHook = setupActions({ activeMedium: localMedium });
    await act(async () => {
      await cleanupHook.result.current.handleDownloadDirect([item1, item2, item3]);
    });

    act(() => {
      vi.advanceTimersByTime(0);
    });
    expect(clickSpy).toHaveBeenCalledTimes(5);

    cleanupHook.unmount();

    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(clickSpy).toHaveBeenCalledTimes(5);
    expect(document.body.querySelectorAll('a')).toHaveLength(0);
  });

  it('falls back from handleDownloadDirect to zip_store archive for directories or batches over 5 items', async () => {
    vi.useFakeTimers();
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
    const downloadUrlSpy = vi.spyOn(fileManagerApi, 'fmDownloadUrl');
    const prepareSpy = vi
      .spyOn(fileManagerApi, 'fmPrepareArchive')
      .mockResolvedValueOnce({
        token: 'tok-dir',
        download_url: '/api/fm/download-archive/tok-dir',
        filename: 'Folder.zip',
        format: 'zip_store',
        file_count: 3,
        total_bytes: 4096,
      })
      .mockResolvedValueOnce({
        token: 'tok-batch',
        download_url: '/api/fm/download-archive/tok-batch',
        filename: 'Batch.zip',
        format: 'zip_store',
        file_count: 6,
        total_bytes: 6144,
      });

    const dirItem = makeFmEntry({
      id: 'dir-1',
      name: 'Season 1',
      path: '/data/strm/Movies/Season 1',
      is_dir: true,
    });
    const sixItems = Array.from({ length: 6 }, (_, idx) =>
      makeFmEntry({
        id: `f-${idx + 1}`,
        name: `File-${idx + 1}.mkv`,
        path: `/data/strm/Movies/File-${idx + 1}.mkv`,
      })
    );

    const { result } = setupActions({ activeMedium: localMedium });

    await act(async () => {
      await result.current.handleDownloadDirect([item1, dirItem]);
    });
    expect(prepareSpy).toHaveBeenCalledWith({
      medium: 'local',
      drive_id: '',
      item_ids: ['i1', 'dir-1'],
      format: 'zip_store',
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({
        type: 'success',
        text: '开始打包下载「Folder.zip」（共 3 个文件）',
      })
    );

    await act(async () => {
      await result.current.handleDownloadDirect(sixItems);
    });
    expect(prepareSpy).toHaveBeenLastCalledWith({
      medium: 'local',
      drive_id: '',
      item_ids: sixItems.map((i) => i.id),
      format: 'zip_store',
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '开始打包下载「Batch.zip」（共 6 个文件）' })
    );
    expect(downloadUrlSpy).not.toHaveBeenCalled();
    expect(clickSpy).toHaveBeenCalledTimes(2);

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(document.body.querySelectorAll('a')).toHaveLength(0);
  });

  it('handles delete/remove/refresh API errors, empty transfer guard, and move migration payload', async () => {
    const user = userEvent.setup();
    const moveSpy = vi.spyOn(fileManagerApi, 'fmMove').mockResolvedValue({
      succeeded: 1,
      failed: 0,
      errors: [],
      messages: [],
    });
    vi.spyOn(fileManagerApi, 'fmDelete').mockRejectedValueOnce(new Error('权限不足'));
    vi.spyOn(fileManagerApi, 'fmNotifyRefresh').mockResolvedValueOnce({
      succeeded: 1,
      failed: 0,
      errors: [],
      messages: [],
    });
    const deleteRootSpy = vi
      .spyOn(fileManagerApi, 'fmDeleteRoot')
      .mockRejectedValueOnce(new Error('移除接口异常'));

    const removableLocal = makeMedium({
      id: 'local:/custom/动漫',
      medium: 'local',
      drive_id: '',
      label: '动漫库',
      root_path: '/custom/动漫',
      removable: true,
    });
    const { result, onAnyPaneShouldReload, onMediaChanged } = setupActions({
      activeMedium: removableLocal,
      selectedItems: [item1],
    });

    // Empty item_ids guard returns early without issuing transfer requests
    await act(async () => {
      await result.current.executeTransfer(
        'move',
        { medium: 'local', drive_id: '', item_ids: [] },
        { medium: 'local', drive_id: '', path: '/dst', folder_id: '' }
      );
    });
    expect(moveSpy).not.toHaveBeenCalled();

    // Move with migration options forwards migration payload
    const migration = {
      enabled: true,
      conflict_policy: 'skip_existing' as const,
      strm_mode: 'regenerate_by_task' as const,
      refresh_emby: true,
      refresh_rclone: true,
    };
    await act(async () => {
      await result.current.executeTransfer(
        'move',
        { medium: 'gdrive', drive_id: 'drv-1', item_ids: ['f-1'] },
        { medium: 'gdrive', drive_id: 'drv-1', path: '/剧集', folder_id: 'fld-1', migration }
      );
    });
    expect(moveSpy).toHaveBeenCalledWith(expect.objectContaining({ migration }));
    expect(onAnyPaneShouldReload).toHaveBeenCalledTimes(1);

    // Notify refresh falls back to default toast when server returns empty messages array
    await act(async () => {
      await result.current.handleNotifyRefresh(false, true);
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '刷新通知已发送' })
    );

    // Delete API failure surfaces error toast
    let delPromise!: Promise<void>;
    act(() => {
      delPromise = result.current.handleDelete([item1]);
    });
    await user.click(await screen.findByRole('button', { name: '确认删除' }));
    await delPromise;
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '权限不足' })
    );

    // Remove custom root cancelled by user does not invoke API
    let cancelRemove!: Promise<void>;
    act(() => {
      cancelRemove = result.current.handleRemoveCustomRoot();
    });
    await user.click(await screen.findByRole('button', { name: '取消' }));
    await cancelRemove;
    expect(deleteRootSpy).not.toHaveBeenCalled();

    // Remove custom root API error surfaces toast without reloading media
    let failRemove!: Promise<void>;
    act(() => {
      failRemove = result.current.handleRemoveCustomRoot();
    });
    await user.click(await screen.findByRole('button', { name: '确认移除' }));
    await failRemove;
    expect(deleteRootSpy).toHaveBeenCalledWith('local:/custom/动漫');
    expect(onMediaChanged).not.toHaveBeenCalled();
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '移除接口异常' })
    );
  });

  it('guards handleMkdir, handleSingleRename, and handleDelete when context or input is missing', async () => {
    const mkdirSpy = vi.spyOn(fileManagerApi, 'fmMkdir');
    const renameSpy = vi.spyOn(fileManagerApi, 'fmRename');
    const deleteSpy = vi.spyOn(fileManagerApi, 'fmDelete');

    const missingCtx = setupActions({
      activeMedium: null,
      listing: null,
      renameTarget: null,
      renameDraft: '   ',
    });

    await act(async () => {
      await missingCtx.result.current.handleMkdir(makeFormEvent());
      await missingCtx.result.current.handleSingleRename(makeFormEvent());
      await missingCtx.result.current.handleDelete([item1]);
    });

    expect(mkdirSpy).not.toHaveBeenCalled();
    expect(renameSpy).not.toHaveBeenCalled();
    expect(deleteSpy).not.toHaveBeenCalled();
    missingCtx.unmount();

    const emptyDelete = setupActions({ renameDraft: '   ' });
    await act(async () => {
      await emptyDelete.result.current.handleSingleRename(makeFormEvent());
      await emptyDelete.result.current.handleDelete([]);
    });

    expect(renameSpy).not.toHaveBeenCalled();
    expect(deleteSpy).not.toHaveBeenCalled();
  });
});
