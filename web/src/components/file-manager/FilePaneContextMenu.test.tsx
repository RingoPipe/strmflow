import { createRef } from 'react';
import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { makeFmEntry } from '../../test/fixtures';
import type { ContextMenuState, PaneLocation } from './fileManagerTypes';
import { FilePaneContextMenu, type FilePaneContextMenuProps } from './FilePaneContextMenu';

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

function createProps(overrides: Partial<FilePaneContextMenuProps> = {}): FilePaneContextMenuProps {
  return {
    ctxMenu: { x: 120, y: 160, kind: 'item', targetEntry: fileEntry },
    menuRef: createRef<HTMLDivElement>(),
    selectedItems: [fileEntry],
    selectedCount: 1,
    displayedCount: 5,
    readOnly: false,
    isGdrive: false,
    canTransferToPeer: true,
    peerLocation,
    onClose: vi.fn(),
    onOpenEntry: vi.fn(),
    onOpenSyncModal: vi.fn(),
    onOpenTransferPicker: vi.fn(),
    onTransferToPeer: vi.fn(),
    onStartRename: vi.fn(),
    onOpenBatchRename: vi.fn(),
    onNotifyRefresh: vi.fn(),
    onCopyPath: vi.fn(),
    onDelete: vi.fn(),
    onRefresh: vi.fn(),
    onOpenMkdir: vi.fn(),
    onToggleSelectAll: vi.fn(),
    onOpenCompareStrm: vi.fn(),
    onOpenLocalOrganize: vi.fn(),
    ...overrides,
  };
}

describe('FilePaneContextMenu', () => {
  it('renders nothing when ctxMenu has never been opened', () => {
    render(<FilePaneContextMenu {...createProps({ ctxMenu: null })} />);
    expect(screen.queryByRole('menu')).not.toBeInTheDocument();
  });

  it('renders item menu with ARIA role="menu"/menuitem semantics, roving arrow/Home/End/Escape/Tab navigation, and zero axe violations', async () => {
    const user = userEvent.setup();
    const props = createProps();

    render(<FilePaneContextMenu {...props} />);

    const menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    const items = within(menu).getAllByRole('menuitem');
    expect(items.length).toBeGreaterThanOrEqual(8);
    for (const item of items) {
      expect(item).toHaveAttribute('tabindex', '-1');
    }
    expect(within(menu).getAllByRole('separator').length).toBeGreaterThanOrEqual(2);

    // First menuitem is auto-focused on open
    expect(items[0]).toHaveFocus();
    expect(items[0]).toHaveTextContent('预览 / 编辑');

    // ArrowDown, End, wrap-around, ArrowUp, Home
    await user.keyboard('{ArrowDown}');
    expect(items[1]).toHaveFocus();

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
    expect(props.onClose).toHaveBeenCalledWith(true);

    // Tab closes menu with restoreFocus=false
    await user.keyboard('{Tab}');
    expect(props.onClose).toHaveBeenCalledWith(false);
  });

  it('triggers item menu callbacks for folder, multi-select, GDrive, and read-only states', async () => {
    const user = userEvent.setup();

    // Folder + GDrive + writable
    const gdProps = createProps({
      ctxMenu: { x: 80, y: 100, kind: 'item', targetEntry: folderEntry },
      selectedItems: [folderEntry],
      isGdrive: true,
      readOnly: false,
      canTransferToPeer: true,
    });
    const { rerender } = render(<FilePaneContextMenu {...gdProps} />);

    let menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    expect(within(menu).getByRole('menuitem', { name: /打开文件夹/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /同步到本地/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /刷 Rclone 缓存/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /移入回收站/ })).toBeInTheDocument();

    await user.click(within(menu).getByRole('menuitem', { name: /同步到本地/ }));
    expect(gdProps.onClose).toHaveBeenCalledWith(false);
    expect(gdProps.onOpenSyncModal).toHaveBeenCalledTimes(1);

    // Multi-select hides single-item open/rename and shows batch header
    const multiProps = createProps({
      ctxMenu: { x: 80, y: 100, kind: 'item', targetEntry: fileEntry },
      selectedItems: [fileEntry, folderEntry],
      selectedCount: 2,
      isGdrive: false,
      readOnly: false,
    });
    rerender(<FilePaneContextMenu {...multiProps} />);
    menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    expect(within(menu).getByText('已选 2 项批量操作')).toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /预览 \/ 编辑/ })).not.toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /^重命名/ })).not.toBeInTheDocument();

    await user.click(within(menu).getByRole('menuitem', { name: /复制到对侧栏/ }));
    expect(multiProps.onClose).toHaveBeenCalledWith(true);
    expect(multiProps.onTransferToPeer).toHaveBeenCalledWith('copy', peerLocation);

    await user.click(within(menu).getByRole('menuitem', { name: /删除/ }));
    expect(multiProps.onDelete).toHaveBeenCalledWith([fileEntry, folderEntry]);

    // Read-only hides move, rename, batch rename, and delete
    const roProps = createProps({
      readOnly: true,
      canTransferToPeer: true,
    });
    rerender(<FilePaneContextMenu {...roProps} />);
    menu = await screen.findByRole('menu', { name: '文件操作菜单' });
    expect(within(menu).getByRole('menuitem', { name: /复制到\.\.\./ })).toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /移动到\.\.\./ })).not.toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /移动到对侧栏/ })).not.toBeInTheDocument();
    expect(
      within(menu).queryByRole('menuitem', { name: /智能批量重命名/ })
    ).not.toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /删除/ })).not.toBeInTheDocument();
  });

  it('renders blank-area context menu for local and GDrive panes with actions and zero axe violations', async () => {
    const user = userEvent.setup();
    const blankCtx: ContextMenuState = { x: 40, y: 60, kind: 'blank' };

    const localProps = createProps({
      ctxMenu: blankCtx,
      isGdrive: false,
      readOnly: false,
      selectedCount: 5,
      displayedCount: 5,
    });
    const { rerender } = render(<FilePaneContextMenu {...localProps} />);

    let menu = await screen.findByRole('menu', { name: '目录操作菜单' });
    expect(within(menu).getByRole('menuitem', { name: /取消全选/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /新建文件夹/ })).toBeInTheDocument();
    expect(within(menu).getByRole('menuitem', { name: /本地目录整理/ })).toBeInTheDocument();

    const axeResults = await axe.run(menu, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    await user.click(within(menu).getByRole('menuitem', { name: /新建文件夹/ }));
    expect(localProps.onOpenMkdir).toHaveBeenCalledTimes(1);

    await user.click(within(menu).getByRole('menuitem', { name: /本地目录整理/ }));
    expect(localProps.onOpenLocalOrganize).toHaveBeenCalledTimes(1);

    // GDrive blank menu (partial selection, read-only)
    const gdBlankProps = createProps({
      ctxMenu: blankCtx,
      isGdrive: true,
      readOnly: true,
      selectedCount: 0,
      displayedCount: 5,
    });
    rerender(<FilePaneContextMenu {...gdBlankProps} />);
    menu = await screen.findByRole('menu', { name: '目录操作菜单' });
    expect(within(menu).getByRole('menuitem', { name: /全选当前列表/ })).toBeInTheDocument();
    expect(within(menu).queryByRole('menuitem', { name: /新建文件夹/ })).not.toBeInTheDocument();

    await user.click(within(menu).getByRole('menuitem', { name: /实时刷新 \(API\)/ }));
    expect(gdBlankProps.onRefresh).toHaveBeenCalledWith(true);

    await user.click(within(menu).getByRole('menuitem', { name: /对照本地 STRM/ }));
    expect(gdBlankProps.onOpenCompareStrm).toHaveBeenCalledTimes(1);
  });
});
