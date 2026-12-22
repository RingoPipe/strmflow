import { createRef } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { FM_ARCHIVE_FORMATS } from '../../api/filemanager';
import { makeFmEntry } from '../../test/fixtures';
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

    archiveTrigger.focus();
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
});
