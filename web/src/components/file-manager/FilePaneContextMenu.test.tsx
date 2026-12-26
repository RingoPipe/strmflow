import { createRef } from 'react';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { FM_ARCHIVE_FORMATS } from '../../api/filemanager';
import {
  installFetchRouter,
  makeDrive,
  makeFmEntry,
  makeMedium,
  makeTask,
} from '../../test/fixtures';
import { FileManagerPanel } from '../FileManagerPanel';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { setAppDomainsStateForTest } from '../../stores/appDomainsStore';
import { getToasts } from '../../stores/toastStore';
import type { ContextMenuState, PaneLocation } from './fileManagerTypes';
import type { FilePaneController } from './hooks/useFilePaneState';
import { FilePaneContextMenu } from './FilePaneContextMenu';
import { FilePaneProvider } from './context/FilePaneProvider';

const fileEntry = makeFmEntry({
  id: 'file-1',
  name: 'BladeRunner.mkv',
  path: '/data/strm/Movies/BladeRunner.mkv',
  is_dir: false,
});

const folderEntry = makeFmEntry({
  id: 'dir-1',
  name: 'SciFi',
  path: '/data/strm/Movies/SciFi',
  is_dir: true,
  media_kind: 'folder',
});

const peerLocation: PaneLocation = {
  mediumId: 'gdrive:drv-1',
  medium: 'gdrive',
  driveId: 'drv-1',
  path: '/Archive',
  folderId: 'gd-arch',
  readOnly: false,
};

function createController(overrides: Partial<FilePaneController> = {}): FilePaneController {
  return {
    ctxMenu: { x: 120, y: 160, kind: 'item', targetEntry: fileEntry },
    ctxMenuRef: createRef<HTMLDivElement>(),
    selectedItems: [fileEntry],
    selectedIds: new Set([fileEntry.id]),
    displayedEntries: [fileEntry, folderEntry, fileEntry, folderEntry, fileEntry],
    readOnly: false,
    busyAction: false,
    isGdrive: false,
    canTransferToPeer: true,
    peerLocation,
    closeContextMenu: vi.fn(),
    handleOpenEntry: vi.fn(),
    setShowSyncModal: vi.fn(),
    setTransferAction: vi.fn(),
    handleTransferSelectedTo: vi.fn().mockResolvedValue(undefined),
    handleStartRename: vi.fn(),
    setShowBatchRename: vi.fn(),
    handleNotifyRefresh: vi.fn().mockResolvedValue(undefined),
    handleCopyPath: vi.fn().mockResolvedValue(undefined),
    handleDelete: vi.fn().mockResolvedValue(undefined),
    handleDownloadDirect: vi.fn().mockResolvedValue(undefined),
    handleDownloadArchive: vi.fn().mockResolvedValue(undefined),
    refreshCurrent: vi.fn().mockResolvedValue(undefined),
    setMkdirName: vi.fn(),
    setShowMkdir: vi.fn(),
    toggleSelectAll: vi.fn(),
    setShowCompareStrm: vi.fn(),
    setShowLocalOrganize: vi.fn(),
    ...overrides,
  } as unknown as FilePaneController;
}

describe('FilePaneContextMenu', () => {
  it('renders nothing when ctxMenu has never been opened', () => {
    render(
      <FilePaneProvider ctrl={createController({ ctxMenu: null })}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('renders item menu with ARIA role="menu"/menuitem semantics, roving arrow/Home/End/Escape/Tab navigation, and zero axe violations', async () => {
    const user = userEvent.setup();
    const ctrl = createController();

    render(
      <FilePaneProvider ctrl={ctrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );

    const menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    const items = within(menu).getAllByRole('menuitem');
    expect(items.length).toBeGreaterThanOrEqual(8);
    expect(items[0]).toHaveAttribute('tabindex', '0');
    for (const item of items.slice(1)) {
      expect(item).toHaveAttribute('tabindex', '-1');
    }
    expect(within(menu).getAllByRole('separator').length).toBeGreaterThanOrEqual(2);

    // First menuitem is auto-focused on open
    expect(items[0]).toHaveFocus();
    expect(items[0]).toHaveTextContent('预览 / 编辑');

    // ArrowDown, End, wrap-around, ArrowUp, Home
    await user.keyboard('{ArrowDown}');
    expect(items[1]).toHaveFocus();
    expect(items[1]).toHaveAttribute('tabindex', '0');
    expect(items[0]).toHaveAttribute('tabindex', '-1');

    await user.keyboard('{End}');
    expect(items[items.length - 1]).toHaveFocus();

    await user.keyboard('{ArrowDown}');
    expect(items[0]).toHaveFocus();

    await user.keyboard('{ArrowUp}');
    expect(items[items.length - 1]).toHaveFocus();

    await user.keyboard('{Home}');
    expect(items[0]).toHaveFocus();

    // Axe accessibility audit on rendered menu
    const axeResults = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    // Escape closes menu with restoreFocus=true
    await user.keyboard('{Escape}');
    expect(ctrl.closeContextMenu).toHaveBeenCalledWith(true);

    // Tab closes menu with restoreFocus=false
    await user.keyboard('{Tab}');
    expect(ctrl.closeContextMenu).toHaveBeenCalledWith(false);
  });

  it('triggers item menu callbacks for folder, multi-select, GDrive, and read-only states', async () => {
    const user = userEvent.setup();

    // Folder + GDrive + writable
    const gdCtrl = createController({
      ctxMenu: { x: 80, y: 100, kind: 'item', targetEntry: folderEntry },
      selectedItems: [folderEntry],
      selectedIds: new Set([folderEntry.id]),
      isGdrive: true,
      readOnly: false,
      canTransferToPeer: true,
    });
    const { rerender } = render(
      <FilePaneProvider ctrl={gdCtrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );

    let menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    expect(within(menu).getByRole('menuitem', { name: /打开文件夹/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /同步到本地/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /刷 Rclone 缓存/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /移入回收站/ })).toBeInTheDocument();

    await user.click(within(menu).getByRole('menuitem', { name: /同步到本地/ }));
    expect(gdCtrl.closeContextMenu).toHaveBeenCalledWith(false);
    expect(gdCtrl.setShowSyncModal).toHaveBeenCalledWith(true);

    // Multi-select hides single-item open/rename and shows batch header
    const multiCtrl = createController({
      ctxMenu: { x: 80, y: 100, kind: 'item', targetEntry: fileEntry },
      selectedItems: [fileEntry, folderEntry],
      selectedIds: new Set([fileEntry.id, folderEntry.id]),
      isGdrive: false,
      readOnly: false,
    });
    rerender(
      <FilePaneProvider ctrl={multiCtrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );
    menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    expect(within(menu).getByText('已选 2 项批量操作')).toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /预览 \/ 编辑/ })).not.toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /^重命名/ })).not.toBeInTheDocument();

    await user.click(within(menu).getByRole('menuitem', { name: /复制到对侧栏/ }));
    expect(multiCtrl.closeContextMenu).toHaveBeenCalledWith(true);
    expect(multiCtrl.handleTransferSelectedTo).toHaveBeenCalledWith('copy', {
      medium: peerLocation.medium,
      drive_id: peerLocation.driveId,
      path: peerLocation.path,
      folder_id: peerLocation.folderId,
    });

    await user.click(within(menu).getByRole('menuitem', { name: /删除/ }));
    expect(multiCtrl.handleDelete).toHaveBeenCalledWith([fileEntry, folderEntry]);

    // Read-only hides move, rename, batch rename, and delete
    const roCtrl = createController({
      readOnly: true,
      canTransferToPeer: true,
    });
    rerender(
      <FilePaneProvider ctrl={roCtrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );
    menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    expect(within(menu).getByRole('menuitem', { name: /复制到\.\.\./ })).toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /移动到\.\.\./ })).not.toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /移动到对侧栏/ })).not.toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /批量重命名/ })).not.toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /删除/ })).not.toBeInTheDocument();
  });

  it('renders blank-area context menu for local and GDrive panes with actions and zero axe violations', async () => {
    const user = userEvent.setup();
    const blankCtx: ContextMenuState = { x: 40, y: 60, kind: 'blank' };

    const localCtrl = createController({
      ctxMenu: blankCtx,
      isGdrive: false,
      readOnly: false,
      selectedIds: new Set(['1', '2', '3', '4', '5']),
    });
    const { rerender } = render(
      <FilePaneProvider ctrl={localCtrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );

    let menu = await screen.findByRole('menu', { name: '目录操作菜单' });
    expect(within(menu).getByRole('menuitem', { name: /取消全选/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /新建文件夹/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /本地目录整理/ })).toBeInTheDocument();

    const axeResults = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    await user.click(within(menu).getByRole('menuitem', { name: /新建文件夹/ }));
    expect(localCtrl.setMkdirName).toHaveBeenCalledWith('');
    expect(localCtrl.setShowMkdir).toHaveBeenCalledWith(true);

    await user.click(within(menu).getByRole('menuitem', { name: /本地目录整理/ }));
    expect(localCtrl.setShowLocalOrganize).toHaveBeenCalledWith(true);

    // GDrive blank menu (partial selection, read-only)
    const gdBlankCtrl = createController({
      ctxMenu: blankCtx,
      isGdrive: true,
      readOnly: true,
      selectedIds: new Set(),
    });
    rerender(
      <FilePaneProvider ctrl={gdBlankCtrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );
    menu = await screen.findByRole('menu', { name: '目录操作菜单' });
    expect(within(menu).getByRole('menuitem', { name: /全选当前列表/ })).toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /新建文件夹/ })).not.toBeInTheDocument();

    await user.click(within(menu).getByRole('menuitem', { name: /实时刷新 \(API\)/ }));
    expect(gdBlankCtrl.refreshCurrent).toHaveBeenCalledWith(true);

    await user.click(within(menu).getByRole('menuitem', { name: /对照本地 STRM/ }));
    expect(gdBlankCtrl.setShowCompareStrm).toHaveBeenCalledWith(true);
  });

  it('renders archive submenu items with inset focus-visible ring and without outline-none', async () => {
    const user = userEvent.setup();
    const ctrl = createController();

    render(
      <FilePaneProvider ctrl={ctrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );

    const menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    const archiveTrigger = within(menu).getByRole('menuitem', { name: /打包下载/ });
    expect(archiveTrigger).toHaveClass('focus-visible:outline-offset-[-2px]');
    expect(archiveTrigger).not.toHaveClass('outline-none');
    expect(archiveTrigger).not.toHaveClass('focus:outline-none');

    act(() => {
      archiveTrigger.focus();
    });
    await user.keyboard('{ArrowRight}');

    const firstFormatItem = await screen.findByRole('menuitem', {
      name: new RegExp(FM_ARCHIVE_FORMATS[0].label),
    });
    const subMenu = firstFormatItem.closest('[role="menu"]') as HTMLElement;
    expect(subMenu).not.toBeNull();

    const formatItems = within(subMenu).getAllByRole('menuitem');
    expect(formatItems).toHaveLength(FM_ARCHIVE_FORMATS.length);
    for (const item of formatItems) {
      expect(item).toHaveClass('focus-visible:outline-offset-[-2px]');
      expect(item).not.toHaveClass('outline-none');
      expect(item).not.toHaveClass('focus:outline-none');
    }

    await user.click(formatItems[0]);
    expect(ctrl.closeContextMenu).toHaveBeenCalledWith(false);
    expect(ctrl.handleDownloadArchive).toHaveBeenCalledWith(
      [fileEntry],
      FM_ARCHIVE_FORMATS[0].value
    );
  });

  it('wires remaining item and blank menu actions including rename, transfer, download, refresh, and CJK entries', async () => {
    const user = userEvent.setup();
    const cjkEntry = makeFmEntry({
      id: 'cjk-1',
      name: '进击的巨人 最终季.mkv',
      path: '/媒体库/动漫/进击的巨人 最终季.mkv',
      is_dir: false,
    });

    const localCtrl = createController({
      ctxMenu: { x: 100, y: 120, kind: 'item', targetEntry: cjkEntry },
      selectedItems: [cjkEntry],
      selectedIds: new Set([cjkEntry.id]),
      isGdrive: false,
      readOnly: false,
      canTransferToPeer: true,
    });

    const { rerender } = render(
      <FilePaneProvider ctrl={localCtrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );

    let menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    await user.click(within(menu).getByRole('menuitem', { name: /预览 \/ 编辑/ }));
    expect(localCtrl.handleOpenEntry).toHaveBeenCalledWith(cjkEntry);

    await user.click(within(menu).getByRole('menuitem', { name: /下载文件/ }));
    expect(localCtrl.handleDownloadDirect).toHaveBeenCalledWith([cjkEntry]);

    await user.click(within(menu).getByRole('menuitem', { name: /复制到\.\.\./ }));
    expect(localCtrl.setTransferAction).toHaveBeenCalledWith('copy');

    await user.click(within(menu).getByRole('menuitem', { name: /移动到\.\.\./ }));
    expect(localCtrl.setTransferAction).toHaveBeenCalledWith('move');

    await user.click(within(menu).getByRole('menuitem', { name: /移动到对侧栏/ }));
    expect(localCtrl.handleTransferSelectedTo).toHaveBeenCalledWith('move', {
      medium: peerLocation.medium,
      drive_id: peerLocation.driveId,
      path: peerLocation.path,
      folder_id: peerLocation.folderId,
    });

    await user.click(within(menu).getByRole('menuitem', { name: /^重命名/ }));
    expect(localCtrl.handleStartRename).toHaveBeenCalledWith(cjkEntry);

    await user.click(within(menu).getByRole('menuitem', { name: /批量重命名/ }));
    expect(localCtrl.setShowBatchRename).toHaveBeenCalledWith(true);

    await user.click(within(menu).getByRole('menuitem', { name: /刷 Emby 媒体库/ }));
    expect(localCtrl.handleNotifyRefresh).toHaveBeenCalledWith(false, true, [cjkEntry.path]);

    const gdCtrl = createController({
      ctxMenu: { x: 100, y: 120, kind: 'item', targetEntry: cjkEntry },
      selectedItems: [cjkEntry],
      selectedIds: new Set([cjkEntry.id]),
      isGdrive: true,
      readOnly: false,
      canTransferToPeer: false,
    });
    rerender(
      <FilePaneProvider ctrl={gdCtrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );
    menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    await user.click(within(menu).getByRole('menuitem', { name: /刷 Rclone 缓存/ }));
    expect(gdCtrl.handleNotifyRefresh).toHaveBeenCalledWith(true, false, [cjkEntry.path]);

    const blankCtrl = createController({
      ctxMenu: { x: 20, y: 30, kind: 'blank' },
      isGdrive: false,
      readOnly: false,
      selectedIds: new Set(),
    });
    rerender(
      <FilePaneProvider ctrl={blankCtrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );
    menu = await screen.findByRole('menu', { name: '目录操作菜单' });
    await user.click(within(menu).getByRole('menuitem', { name: /刷新列表/ }));
    expect(blankCtrl.refreshCurrent).toHaveBeenCalledWith(false);

    await user.click(within(menu).getByRole('menuitem', { name: /全选当前列表/ }));
    expect(blankCtrl.toggleSelectAll).toHaveBeenCalledTimes(1);
  });

  it('disables refresh and delete menuitems while busyAction is true', async () => {
    const busyCtrl = createController({
      ctxMenu: { x: 100, y: 120, kind: 'item', targetEntry: fileEntry },
      selectedItems: [fileEntry],
      selectedIds: new Set([fileEntry.id]),
      isGdrive: false,
      readOnly: false,
      busyAction: true,
    });

    render(
      <FilePaneProvider ctrl={busyCtrl}>
        <FilePaneContextMenu />
      </FilePaneProvider>
    );

    const menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    expect(within(menu).getByRole('menuitem', { name: /刷 Emby 媒体库/ })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
    expect(within(menu).getByRole('menuitem', { name: /删除/ })).toHaveAttribute(
      'aria-disabled',
      'true'
    );
  });
});

describe('FilePaneContextMenu keyboard accessibility and ARIA semantics', () => {
  function setupFileManagerWithEntries() {
    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });
    const entryA = makeFmEntry({
      id: 'local-file-1',
      name: 'Inception.mkv',
      path: '/data/strm/Inception.mkv',
    });

    installFetchRouter({
      'GET /api/fm/media': () => [localMedium],
      'GET /api/fm/list': () => ({
        medium: 'local',
        drive_id: '',
        current_path: '/data/strm',
        current_id: '/data/strm',
        source: 'local',
        read_only: false,
        breadcrumbs: [{ name: '本地 STRM', path: '/data/strm', id: '/data/strm' }],
        entries: [entryA],
      }),
    });

    setAppDomainsStateForTest({ tasks: [makeTask()], drives: [makeDrive()] });
    render(
      <ConfirmProvider>
        <FileManagerPanel />
      </ConfirmProvider>
    );

    return { entryA };
  }

  it('opens from per-row More actions button with ARIA roles, supports roving focus, and restores focus on Escape without clearing selection', async () => {
    const user = userEvent.setup();
    setupFileManagerWithEntries();

    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    const moreBtn = screen.getByRole('button', { name: '更多操作 Inception.mkv' });
    expect(moreBtn).toHaveAttribute('aria-haspopup', 'menu');
    expect(moreBtn).toHaveAttribute('aria-expanded', 'false');

    await user.click(moreBtn);

    const menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    expect(menu).toHaveClass(
      'data-[state=open]:animate-popover-in',
      'data-[state=closed]:animate-popover-out'
    );
    expect(moreBtn).toHaveAttribute('aria-expanded', 'true');

    const items = within(menu).getAllByRole('menuitem');
    expect(items.length).toBeGreaterThanOrEqual(6);
    expect(items[0]).toHaveAttribute('tabindex', '0');
    items.slice(1).forEach((item) => {
      expect(item).toHaveAttribute('tabindex', '-1');
    });
    expect(within(menu).getAllByRole('separator').length).toBeGreaterThanOrEqual(2);

    // Focus moves to first menuitem on open
    expect(items[0]).toHaveFocus();

    // ArrowDown moves to second item
    await user.keyboard('{ArrowDown}');
    expect(items[1]).toHaveFocus();
    expect(items[1]).toHaveAttribute('tabindex', '0');
    expect(items[0]).toHaveAttribute('tabindex', '-1');

    // End moves to last item
    await user.keyboard('{End}');
    expect(items[items.length - 1]).toHaveFocus();

    // ArrowDown from last wraps to first
    await user.keyboard('{ArrowDown}');
    expect(items[0]).toHaveFocus();

    // ArrowUp from first wraps to last
    await user.keyboard('{ArrowUp}');
    expect(items[items.length - 1]).toHaveFocus();

    // Home moves to first
    await user.keyboard('{Home}');
    expect(items[0]).toHaveFocus();

    // Escape closes menu, restores focus to trigger, and preserves row selection
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(moreBtn).toHaveAttribute('aria-expanded', 'false');
    expect(moreBtn).toHaveFocus();
    expect(screen.getByRole('checkbox', { name: '选择 Inception.mkv' })).toBeChecked();
  });

  it('opens via Shift+F10 and invokes Copy Path from keyboard while restoring focus', async () => {
    const user = userEvent.setup();
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, 'clipboard', {
      configurable: true,
      value: { writeText },
    });

    setupFileManagerWithEntries();
    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    const rowCheckbox = screen.getByRole('checkbox', { name: '选择 Inception.mkv' });
    rowCheckbox.focus();
    expect(rowCheckbox).toHaveFocus();

    fireEvent.keyDown(rowCheckbox, { key: 'F10', shiftKey: true });

    const menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    const items = within(menu).getAllByRole('menuitem');
    expect(items[0]).toHaveFocus();

    // Navigate to Copy Path (second to last item before Delete) using End then ArrowUp
    await user.keyboard('{End}');
    await user.keyboard('{ArrowUp}');
    const copyPathItem = within(menu).getByRole('menuitem', { name: '复制路径' });
    expect(copyPathItem).toHaveFocus();

    // Invoke Copy Path with Enter
    await user.keyboard('{Enter}');

    await waitFor(() => {
      expect(writeText).toHaveBeenCalledWith('/data/strm/Inception.mkv');
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'info', text: '已复制路径：/data/strm/Inception.mkv' })
      );
    });
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
    expect(rowCheckbox).toHaveFocus();
  });

  it('opens blank-area menu via Shift+F10 on non-row table element and closes on Tab', async () => {
    const user = userEvent.setup();
    setupFileManagerWithEntries();

    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    const selectAllCheckbox = screen.getByRole('checkbox', { name: '全选当前目录' });
    selectAllCheckbox.focus();
    fireEvent.keyDown(selectAllCheckbox, { key: 'F10', shiftKey: true });

    const blankMenu = await screen.findByRole('menu', { name: '目录操作菜单' });
    const blankItems = within(blankMenu).getAllByRole('menuitem');
    expect(blankItems[0]).toHaveFocus();
    expect(within(blankMenu).getByRole('menuitem', { name: '刷新列表' })).toBeInTheDocument();

    await user.keyboard('{Tab}');
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('renders inline directory path input with accessible focus-visible ring and border styles', async () => {
    const user = userEvent.setup();
    setupFileManagerWithEntries();

    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '跳转路径' }));
    const pathInput = screen.getByRole('textbox', { name: '输入目录路径' });
    expect(pathInput).toHaveClass('focus-visible:border-ink-success');
    expect(pathInput).not.toHaveClass(
      'focus:outline-none',
      'focus-visible:outline-none',
      'focus-visible:ring-blue-500/40'
    );
  });

  it('lazy-loads AddCustomRootModal and BatchRenameModal on demand', async () => {
    const user = userEvent.setup();
    setupFileManagerWithEntries();

    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    // Open lazy AddCustomRootModal from FileManagerPanel toolbar
    await user.click(screen.getByRole('button', { name: /添加本地目录/ }));
    expect(await screen.findByText(/添加本地常用目录/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '取消' }));

    // Select a file and open lazy BatchRenameModal from FilePaneModals
    await user.click(screen.getByRole('checkbox', { name: '选择 Inception.mkv' }));
    await user.click(screen.getByRole('button', { name: /批量重命名/ }));
    expect(await screen.findByText(/批量重命名（已选/)).toBeInTheDocument();
  });

  it('restores focus to the context menu trigger when a modal opened from the menu closes on Escape', async () => {
    const user = userEvent.setup();
    setupFileManagerWithEntries();

    expect(await screen.findByText('Inception.mkv')).toBeInTheDocument();

    const moreBtn = screen.getByRole('button', { name: '更多操作 Inception.mkv' });
    await user.click(moreBtn);

    const menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    await user.click(within(menu).getByRole('menuitem', { name: /^重命名/ }));

    expect(await screen.findByRole('dialog')).toBeInTheDocument();

    await user.keyboard('{Escape}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      expect(moreBtn).toHaveFocus();
    });
  });
});
