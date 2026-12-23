import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { FM_ARCHIVE_FORMATS } from '../../api/filemanager';
import type { FmEntry, FmListResp } from '../../types/filemanager';
import { makeFmEntry } from '../../test/fixtures';
import type { PaneLocation } from './fileManagerTypes';
import type { FilePaneController } from './hooks/useFilePaneState';
import { FilePaneSelectionBar } from './FilePaneSelectionBar';
import { FilePaneProvider } from './context/FilePaneProvider';

const selectedEntries: FmEntry[] = [
  makeFmEntry({ id: 'f1', name: 'One.mkv', path: '/data/strm/Movies/One.mkv' }),
  makeFmEntry({ id: 'f2', name: 'Two.mkv', path: '/data/strm/Movies/Two.mkv' }),
];

const peerLocation: PaneLocation = {
  mediumId: 'local:/data/archive',
  medium: 'local',
  driveId: '',
  path: '/data/archive',
  folderId: '/data/archive',
  readOnly: false,
};

const defaultListing: FmListResp = {
  medium: 'local',
  drive_id: '',
  current_path: '/data/strm/Movies',
  current_id: '/data/strm/Movies',
  source: 'local',
  read_only: false,
  breadcrumbs: [{ name: 'Movies', path: '/data/strm/Movies', id: '/data/strm/Movies' }],
  entries: selectedEntries,
};

function createMockController(overrides: Partial<FilePaneController> = {}): FilePaneController {
  const base = {
    isActivePane: true,
    compact: false,
    peerLocation,
    anchorIdxRef: { current: 1 as number | null },
    listing: defaultListing,
    setSelectedIds: vi.fn(),
    setShowBatchRename: vi.fn(),
    setTransferAction: vi.fn(),
    setShowSyncModal: vi.fn(),
    busyAction: false,
    entryCounts: { total: 10, folders: 3, files: 7 },
    selectedItems: selectedEntries,
    readOnly: false,
    isGdrive: false,
    handleDelete: vi.fn().mockResolvedValue(undefined),
    handleDownloadDirect: vi.fn().mockResolvedValue(undefined),
    handleDownloadArchive: vi.fn().mockResolvedValue(undefined),
    handleTransferSelectedTo: vi.fn().mockResolvedValue(undefined),
    canTransferToPeer: true,
  };

  return { ...base, ...overrides } as unknown as FilePaneController;
}

describe('FilePaneSelectionBar', () => {
  it('hides the batch selection bar when nothing is selected and renders footer counts and compact hints', () => {
    const ctrl = createMockController({
      selectedItems: [],
      compact: false,
      listing: defaultListing,
    });

    const { rerender } = render(
      <FilePaneProvider ctrl={ctrl}>
        <FilePaneSelectionBar />
      </FilePaneProvider>
    );

    expect(screen.queryByText(/已选/)).not.toBeInTheDocument();
    expect(
      screen.getByText(
        /共 10 项（文件夹 3，文件 7） · Ctrl\/Shift 多选 · 双击打开 · 右键菜单 · 支持拖拽/
      )
    ).toBeInTheDocument();
    expect(screen.getByText('/data/strm/Movies')).toBeInTheDocument();

    // Compact mode omits shortcut hint and null listing shows '-'
    rerender(
      <FilePaneProvider
        ctrl={createMockController({ selectedItems: [], compact: true, listing: null })}
      >
        <FilePaneSelectionBar />
      </FilePaneProvider>
    );
    expect(screen.getByText('共 10 项（文件夹 3，文件 7）')).toBeInTheDocument();
    expect(screen.queryByText(/Ctrl\/Shift 多选/)).not.toBeInTheDocument();
    expect(screen.getByText('-')).toBeInTheDocument();
  });

  it('triggers clear selection and all writable local batch actions including peer copy/move and delete', async () => {
    const user = userEvent.setup();
    const ctrl = createMockController({
      isGdrive: false,
      readOnly: false,
      canTransferToPeer: true,
    });

    const { container } = render(
      <FilePaneProvider ctrl={ctrl}>
        <FilePaneSelectionBar />
      </FilePaneProvider>
    );

    expect(screen.getByText('已选 2 项')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '同步' })).not.toBeInTheDocument();

    const axeResults = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    await user.click(screen.getByRole('button', { name: '取消全选' }));
    expect(ctrl.setSelectedIds).toHaveBeenCalledWith(new Set());
    expect(ctrl.anchorIdxRef.current).toBeNull();

    await user.click(screen.getByRole('button', { name: '批量重命名' }));
    expect(ctrl.setShowBatchRename).toHaveBeenCalledWith(true);

    await user.click(screen.getByRole('button', { name: '复制' }));
    expect(ctrl.setTransferAction).toHaveBeenCalledWith('copy');

    await user.click(screen.getByRole('button', { name: '移动' }));
    expect(ctrl.setTransferAction).toHaveBeenCalledWith('move');

    await user.click(screen.getByRole('button', { name: '复制到对侧' }));
    expect(ctrl.handleTransferSelectedTo).toHaveBeenCalledWith('copy', {
      medium: 'local',
      drive_id: '',
      path: '/data/archive',
      folder_id: '/data/archive',
    });

    await user.click(screen.getByRole('button', { name: '移动到对侧' }));
    expect(ctrl.handleTransferSelectedTo).toHaveBeenCalledWith('move', {
      medium: 'local',
      drive_id: '',
      path: '/data/archive',
      folder_id: '/data/archive',
    });

    await user.click(screen.getByRole('button', { name: '删除' }));
    expect(ctrl.handleDelete).toHaveBeenCalledWith(selectedEntries);
  });

  it('renders GDrive sync & trash labels, respects read-only restrictions, and disables buttons while busy', async () => {
    const user = userEvent.setup();

    // GDrive writable
    const gdCtrl = createMockController({
      isGdrive: true,
      readOnly: false,
      canTransferToPeer: false,
    });
    const { rerender } = render(
      <FilePaneProvider ctrl={gdCtrl}>
        <FilePaneSelectionBar />
      </FilePaneProvider>
    );

    await user.click(screen.getByRole('button', { name: '同步' }));
    expect(gdCtrl.setShowSyncModal).toHaveBeenCalledWith(true);
    expect(screen.getByRole('button', { name: '移入回收站' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '复制到对侧' })).not.toBeInTheDocument();

    // Read-only hides mutating actions
    rerender(
      <FilePaneProvider
        ctrl={createMockController({ isGdrive: true, readOnly: true, canTransferToPeer: true })}
      >
        <FilePaneSelectionBar />
      </FilePaneProvider>
    );
    expect(screen.getByRole('button', { name: '同步' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '复制到对侧' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '批量重命名' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '移动' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '移动到对侧' })).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '移入回收站' })).not.toBeInTheDocument();

    // Busy disables transfer and delete actions
    rerender(
      <FilePaneProvider
        ctrl={createMockController({
          isGdrive: false,
          readOnly: false,
          canTransferToPeer: true,
          busyAction: true,
        })}
      >
        <FilePaneSelectionBar />
      </FilePaneProvider>
    );
    expect(screen.getByRole('button', { name: '复制' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '移动' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '复制到对侧' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '移动到对侧' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '删除' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '打包下载' })).toBeDisabled();
  });

  it('opens the archive download PopoverMenu with z-[95], preserves inset focus rings without outline-none, and triggers handleDownloadArchive', async () => {
    const user = userEvent.setup();
    const ctrl = createMockController();

    render(
      <FilePaneProvider ctrl={ctrl}>
        <FilePaneSelectionBar />
      </FilePaneProvider>
    );

    const trigger = screen.getByRole('button', { name: '打包下载' });
    await user.click(trigger);

    const menu = screen.getByRole('menu');
    expect(menu).toHaveClass('z-[95]');
    expect(menu).not.toHaveClass('z-[80]');

    const items = screen.getAllByRole('menuitem');
    expect(items).toHaveLength(FM_ARCHIVE_FORMATS.length);
    expect(items[0]).toHaveFocus();

    for (const item of items) {
      expect(item).toHaveClass('focus-visible:outline-offset-[-2px]');
      expect(item).not.toHaveClass('outline-none');
      expect(item).not.toHaveClass('focus:outline-none');
    }

    await user.keyboard('{ArrowDown}');
    expect(items[1]).toHaveFocus();
    await user.keyboard('{Enter}');

    expect(ctrl.handleDownloadArchive).toHaveBeenCalledWith(
      selectedEntries,
      FM_ARCHIVE_FORMATS[1].value
    );
  });

  it('triggers direct download for single and multi-file selections and prefixes dock label with paneLabel', async () => {
    const user = userEvent.setup();
    const singleFile = [selectedEntries[0]];
    const singleCtrl = createMockController({
      paneLabel: '左侧面板',
      selectedItems: singleFile,
    });

    const { rerender } = render(
      <FilePaneProvider ctrl={singleCtrl}>
        <FilePaneSelectionBar />
      </FilePaneProvider>
    );

    expect(screen.getByRole('region', { name: '左侧面板已选文件批量操作' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '下载' }));
    expect(singleCtrl.handleDownloadDirect).toHaveBeenCalledWith(singleFile);

    const multiCtrl = createMockController({
      selectedItems: selectedEntries,
    });
    rerender(
      <FilePaneProvider ctrl={multiCtrl}>
        <FilePaneSelectionBar />
      </FilePaneProvider>
    );
    await user.click(screen.getByRole('button', { name: '直接下载' }));
    expect(multiCtrl.handleDownloadDirect).toHaveBeenCalledWith(selectedEntries);
  });
});
