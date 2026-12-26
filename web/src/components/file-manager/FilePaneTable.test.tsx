import { useMemo, useState } from 'react';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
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
import { FilePaneRow } from './FilePaneRow';
import { compareFmEntries, FILE_NAME_COLLATOR, useFilePaneState } from './hooks/useFilePaneState';
import type { FmEntry } from '../../types/filemanager';
import type { FilePaneController } from './hooks/useFilePaneState';
import { FilePaneTable } from './FilePaneTable';
import { FilePaneProvider } from './context/FilePaneProvider';
import { TableMobileHeader } from './table/TableMobileHeader';

function makeController(overrides: Partial<FilePaneController> = {}): FilePaneController {
  const activeMedium = makeMedium();
  return {
    paneId: 'left',
    paneLabel: '左侧面板',
    isActivePane: true,
    onActivatePane: vi.fn(),
    media: [activeMedium],
    tasks: [],
    compact: false,
    peerLocation: null,
    dragPayload: null,
    onAnyPaneShouldReload: vi.fn(),
    onMediaChanged: vi.fn().mockResolvedValue(undefined),
    onOpenAddRoot: vi.fn(),
    selectedMediumId: activeMedium.id,
    setSelectedMediumId: vi.fn(),
    activeMedium,
    listing: {
      medium: 'local',
      drive_id: '',
      current_path: '/data/strm',
      current_id: '/data/strm',
      source: 'local',
      read_only: false,
      breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
      entries: [],
    },
    loading: false,
    error: '',
    isMissingRoot: false,
    initializingRoot: false,
    liveMode: false,
    setLiveMode: vi.fn(),
    searchMode: 'local',
    setSearchMode: vi.fn(),
    searchInput: '',
    setSearchInput: vi.fn(),
    deferredSearchInput: '',
    globalResults: null,
    setGlobalResults: vi.fn(),
    searchingGlobal: false,
    pathDraft: '/data/strm',
    setPathDraft: vi.fn(),
    loadDirectory: vi.fn().mockResolvedValue(true),
    refreshCurrent: vi.fn().mockResolvedValue(undefined),
    handleInitMissingRoot: vi.fn().mockResolvedValue(undefined),
    cancelGlobalSearch: vi.fn(),
    handleGlobalSearch: vi.fn().mockResolvedValue(undefined),
    kindFilter: 'all',
    setKindFilter: vi.fn(),
    sortKey: 'name',
    sortAsc: true,
    editingPath: false,
    setEditingPath: vi.fn(),
    selectedIds: new Set<string>(),
    setSelectedIds: vi.fn(),
    anchorIdxRef: { current: null },
    ctxMenu: null,
    setCtxMenu: vi.fn(),
    closeContextMenu: vi.fn(),
    ctxMenuRef: { current: null },
    lastCtxMenuTriggerRef: { current: null },
    toggleSelectAll: vi.fn(),
    handleRowSelect: vi.fn(),
    openRowContextMenu: vi.fn(),
    openBlankContextMenu: vi.fn(),
    openRowContextMenuFromElement: vi.fn(),
    openBlankContextMenuFromElement: vi.fn(),
    showMkdir: false,
    setShowMkdir: vi.fn(),
    mkdirName: '',
    setMkdirName: vi.fn(),
    mkdirBusy: false,
    mkdirError: '',
    setMkdirError: vi.fn(),
    renameTarget: null,
    setRenameTarget: vi.fn(),
    renameDraft: '',
    setRenameDraft: vi.fn(),
    renameBusy: false,
    renameError: '',
    setRenameError: vi.fn(),
    previewTarget: null,
    setPreviewTarget: vi.fn(),
    showBatchRename: false,
    setShowBatchRename: vi.fn(),
    transferAction: null,
    setTransferAction: vi.fn(),
    showSyncModal: false,
    setShowSyncModal: vi.fn(),
    showCompareStrm: false,
    setShowCompareStrm: vi.fn(),
    showLocalOrganize: false,
    setShowLocalOrganize: vi.fn(),
    busyAction: false,
    displayedEntries: [],
    entryCounts: { total: 0, folders: 0, files: 0 },
    selectedItems: [],
    readOnly: false,
    isGdrive: false,
    toggleSort: vi.fn(),
    handleStartRename: vi.fn(),
    handleOpenEntry: vi.fn(),
    handleGoParent: vi.fn(),
    handleMkdir: vi.fn().mockResolvedValue(undefined),
    handleSingleRename: vi.fn().mockResolvedValue(undefined),
    handleDelete: vi.fn().mockResolvedValue(undefined),
    handleTransferSelectedTo: vi.fn().mockResolvedValue(undefined),
    handleNotifyRefresh: vi.fn().mockResolvedValue(undefined),
    handleRemoveCustomRoot: vi.fn().mockResolvedValue(undefined),
    handleCopyPath: vi.fn(),
    handleDownloadDirect: vi.fn().mockResolvedValue(undefined),
    handleDownloadArchive: vi.fn().mockResolvedValue(undefined),
    localMedia: [activeMedium],
    mountMedia: [],
    gdriveMedia: [],
    canTransferToPeer: false,
    suggestedLocalOutputDir: undefined,
    dropHighlight: null,
    setDropHighlight: vi.fn(),
    clearDropHighlightForKey: vi.fn(),
    canDropOntoTarget: vi.fn(() => ({ allowed: true })),
    handleRowDragStart: vi.fn(),
    handleRowDragEnd: vi.fn(),
    handleDragOverTarget: vi.fn(),
    handleDropOnTarget: vi.fn(),
    ...overrides,
  };
}

describe('FilePaneTable', () => {
  it('virtualizes large directory lists using initialRect fallback and renders padding spacer', () => {
    const entries: FmEntry[] = Array.from({ length: 120 }, (_, i) =>
      makeFmEntry({
        id: `entry-${i}`,
        name: `Movie-${String(i + 1).padStart(3, '0')}.mkv`,
        path: `/data/strm/Movie-${String(i + 1).padStart(3, '0')}.mkv`,
        size: (i + 1) * 1024,
      })
    );

    const { container } = render(
      <FilePaneProvider
        ctrl={makeController({
          displayedEntries: entries,
          entryCounts: { total: entries.length, folders: 0, files: entries.length },
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );

    const renderedDataRows = container.querySelectorAll('tbody tr[data-index]');
    expect(renderedDataRows.length).toBeGreaterThan(0);
    expect(renderedDataRows.length).toBeLessThan(entries.length);
    expect(screen.getByText('Movie-001.mkv')).toBeInTheDocument();
    // Bottom spacer row is rendered for off-screen virtualized entries
    const spacerRows = container.querySelectorAll('tbody tr[aria-hidden="true"]');
    expect(spacerRows.length).toBeGreaterThan(0);
  });

  it('triggers sorting headers and select-all checkbox, and hides modified_time header in compact mode', async () => {
    const user = userEvent.setup();
    const entries = [
      makeFmEntry({ id: 'f1', name: 'Alpha.mkv' }),
      makeFmEntry({ id: 'f2', name: 'Beta.mkv' }),
    ];
    const toggleSort = vi.fn();
    const toggleSelectAll = vi.fn();

    const { rerender } = render(
      <FilePaneProvider
        ctrl={makeController({
          displayedEntries: entries,
          selectedIds: new Set(['f1', 'f2']),
          selectedItems: entries,
          toggleSort,
          toggleSelectAll,
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );

    const selectAllCheckbox = screen.getByRole('checkbox', { name: '全选当前目录' });
    expect(selectAllCheckbox).toBeChecked();
    await user.click(selectAllCheckbox);
    expect(toggleSelectAll).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '名称' }));
    await user.click(screen.getByRole('button', { name: '大小' }));
    await user.click(screen.getByRole('button', { name: '修改时间' }));
    expect(toggleSort.mock.calls).toEqual([['name'], ['size'], ['modified_time']]);

    rerender(
      <FilePaneProvider
        ctrl={makeController({
          compact: true,
          displayedEntries: entries,
          toggleSort,
          toggleSelectAll,
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );
    expect(screen.queryByRole('button', { name: '修改时间' })).not.toBeInTheDocument();
  });

  it('renders loading skeletons when loading with no displayed entries', () => {
    const { container } = render(
      <FilePaneProvider ctrl={makeController({ loading: true, displayedEntries: [] })}>
        <FilePaneTable />
      </FilePaneProvider>
    );

    expect(container.querySelectorAll('tbody tr')).toHaveLength(5);
    expect(screen.queryByText('当前目录为空（右键可新建文件夹）')).not.toBeInTheDocument();
  });

  it('renders missing-root initialization state and invokes init/add-root handlers', async () => {
    const user = userEvent.setup();
    const handleInitMissingRoot = vi.fn().mockResolvedValue(undefined);
    const onOpenAddRoot = vi.fn();

    const { rerender } = render(
      <FilePaneProvider
        ctrl={makeController({
          isMissingRoot: true,
          initializingRoot: false,
          handleInitMissingRoot,
          onOpenAddRoot,
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );

    expect(screen.getByText('本地目录尚未创建')).toBeInTheDocument();
    expect(screen.getByText('/data/strm', { selector: 'code' })).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '初始化并创建目录' }));
    expect(handleInitMissingRoot).toHaveBeenCalledTimes(1);

    await user.click(screen.getByRole('button', { name: '选择其他本地目录' }));
    expect(onOpenAddRoot).toHaveBeenCalledTimes(1);

    rerender(
      <FilePaneProvider
        ctrl={makeController({
          isMissingRoot: true,
          initializingRoot: true,
          handleInitMissingRoot,
          onOpenAddRoot,
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );
    expect(screen.getByRole('button', { name: '正在创建...' })).toBeDisabled();
  });

  it('renders error retry state and empty states for both unfiltered and filtered views', async () => {
    const user = userEvent.setup();
    const refreshCurrent = vi.fn().mockResolvedValue(undefined);

    const { rerender } = render(
      <FilePaneProvider
        ctrl={makeController({
          error: 'permission denied',
          displayedEntries: [],
          refreshCurrent,
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );

    expect(screen.getByText('目录列表加载失败，请检查权限或目录状态后重试。')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '重新加载' }));
    expect(refreshCurrent).toHaveBeenCalledWith(false);

    rerender(
      <FilePaneProvider ctrl={makeController({ displayedEntries: [], searchInput: '' })}>
        <FilePaneTable />
      </FilePaneProvider>
    );
    expect(screen.getByText('当前目录为空（右键可新建文件夹）')).toBeInTheDocument();

    rerender(
      <FilePaneProvider ctrl={makeController({ displayedEntries: [], searchInput: 'nonexistent' })}>
        <FilePaneTable />
      </FilePaneProvider>
    );
    expect(screen.getByText('没有匹配的文件或文件夹')).toBeInTheDocument();
  });

  it('renders drop highlight banner for allowed and forbidden states and handles desktop keyboard context menu and cross-pane drop', () => {
    const openBlankContextMenuFromElement = vi.fn();
    const handleDragOverTarget = vi.fn();
    const clearDropHighlightForKey = vi.fn();
    const handleDropOnTarget = vi.fn();
    const externalPayload = {
      srcPaneId: 'right',
      srcMedium: 'local' as const,
      srcDriveId: '',
      srcPath: '/other',
      srcReadOnly: false,
      items: [{ id: 'x1', name: 'Demo.mkv', path: '/other/Demo.mkv', is_dir: false }],
    };

    const { rerender } = render(
      <FilePaneProvider
        ctrl={makeController({
          dropHighlight: {
            targetKey: '__pane__',
            label: '移动到 /data/strm',
            action: 'move',
            sameStore: true,
            forbidden: false,
          },
          dragPayload: externalPayload,
          openBlankContextMenuFromElement,
          handleDragOverTarget,
          clearDropHighlightForKey,
          handleDropOnTarget,
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );

    expect(screen.getByText('移动到 /data/strm')).toBeInTheDocument();

    const tableRegion = screen.getByRole('region', { name: '文件列表' });
    fireEvent.keyDown(tableRegion, { key: 'F10', shiftKey: true });
    fireEvent.keyDown(tableRegion, { key: 'ContextMenu' });
    expect(openBlankContextMenuFromElement).toHaveBeenCalledTimes(2);

    fireEvent.dragOver(tableRegion);
    expect(handleDragOverTarget).toHaveBeenCalledWith(
      expect.anything(),
      '__pane__',
      '/data/strm',
      '/data/strm'
    );
    fireEvent.dragLeave(tableRegion, { relatedTarget: document.body });
    expect(clearDropHighlightForKey).toHaveBeenCalledWith('__pane__');
    fireEvent.drop(tableRegion);
    expect(handleDropOnTarget).toHaveBeenCalledWith(expect.anything(), '/data/strm', '/data/strm');

    rerender(
      <FilePaneProvider
        ctrl={makeController({
          dropHighlight: {
            targetKey: '__pane__',
            label: '目标为只读目录',
            action: 'move',
            sameStore: true,
            forbidden: true,
          },
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );
    expect(screen.getByText('目标为只读目录')).toBeInTheDocument();
  });

  it('renders mobile loading, missing-root, error retry, and empty states', async () => {
    const user = userEvent.setup();
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query.includes('max-width: 767px'),
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));

    try {
      const handleInitMissingRoot = vi.fn().mockResolvedValue(undefined);
      const onOpenAddRoot = vi.fn();
      const refreshCurrent = vi.fn().mockResolvedValue(undefined);

      const { rerender, container } = render(
        <FilePaneProvider ctrl={makeController({ loading: true, displayedEntries: [] })}>
          <FilePaneTable />
        </FilePaneProvider>
      );
      expect(container.querySelectorAll('.h-12.w-full.rounded-lg')).toHaveLength(4);

      rerender(
        <FilePaneProvider
          ctrl={makeController({
            isMissingRoot: true,
            initializingRoot: false,
            handleInitMissingRoot,
            onOpenAddRoot,
          })}
        >
          <FilePaneTable />
        </FilePaneProvider>
      );
      expect(screen.getByText('本地目录尚未创建')).toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: '初始化并创建目录' }));
      expect(handleInitMissingRoot).toHaveBeenCalledTimes(1);
      await user.click(screen.getByRole('button', { name: '选择其他本地目录' }));
      expect(onOpenAddRoot).toHaveBeenCalledTimes(1);

      rerender(
        <FilePaneProvider
          ctrl={makeController({
            isMissingRoot: true,
            initializingRoot: true,
            handleInitMissingRoot,
          })}
        >
          <FilePaneTable />
        </FilePaneProvider>
      );
      expect(screen.getByRole('button', { name: '正在创建...' })).toBeDisabled();

      rerender(
        <FilePaneProvider
          ctrl={makeController({
            error: 'disk offline',
            displayedEntries: [],
            refreshCurrent,
          })}
        >
          <FilePaneTable />
        </FilePaneProvider>
      );
      expect(screen.getByText('目录列表加载失败，请重试。')).toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: '重新加载' }));
      expect(refreshCurrent).toHaveBeenCalledWith(false);

      rerender(
        <FilePaneProvider ctrl={makeController({ displayedEntries: [], searchInput: '' })}>
          <FilePaneTable />
        </FilePaneProvider>
      );
      expect(screen.getByText('当前目录为空')).toBeInTheDocument();

      rerender(
        <FilePaneProvider
          ctrl={makeController({
            displayedEntries: [],
            searchInput: 'missing',
            sortKey: 'size',
            sortAsc: false,
          })}
        >
          <FilePaneTable />
        </FilePaneProvider>
      );
      expect(screen.getByText('没有匹配的文件或文件夹')).toBeInTheDocument();
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });

  it('renders mobile rows with CJK filenames and wires mobile header sorting and select-all controls', async () => {
    const user = userEvent.setup();
    const originalMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query.includes('max-width: 767px'),
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));

    try {
      const toggleSort = vi.fn();
      const toggleSelectAll = vi.fn();
      const entries = Array.from({ length: 40 }, (_, i) =>
        makeFmEntry({
          id: `m-${i}`,
          name: `进击的巨人 第${String(i + 1).padStart(2, '0')}集.mkv`,
          path: `/媒体库/进击的巨人 第${String(i + 1).padStart(2, '0')}集.mkv`,
          size: (i + 1) * 1024,
        })
      );

      render(
        <FilePaneProvider
          ctrl={makeController({
            displayedEntries: entries,
            selectedIds: new Set(['m-0']),
            sortKey: 'name',
            sortAsc: true,
            toggleSort,
            toggleSelectAll,
          })}
        >
          <FilePaneTable />
        </FilePaneProvider>
      );

      expect(screen.getByText('进击的巨人 第01集.mkv')).toBeInTheDocument();
      expect(screen.getByRole('checkbox', { name: '选择 进击的巨人 第01集.mkv' })).toBeChecked();

      await user.click(screen.getByRole('checkbox', { name: '全选当前目录' }));
      expect(toggleSelectAll).toHaveBeenCalledTimes(1);

      await user.click(screen.getByRole('button', { name: '名称' }));
      await user.click(screen.getByRole('button', { name: '大小' }));
      await user.click(screen.getByRole('button', { name: '修改时间' }));
      expect(toggleSort).toHaveBeenNthCalledWith(1, 'name');
      expect(toggleSort).toHaveBeenNthCalledWith(2, 'size');
      expect(toggleSort).toHaveBeenNthCalledWith(3, 'modified_time');
    } finally {
      window.matchMedia = originalMatchMedia;
    }
  });
});

describe('FilePaneTable virtualization and memoized counts', () => {
  it('renders bounded DOM rows for 2,100 entries in single and dual-pane modes while preserving counts, Shift-click range selection, and sorting', async () => {
    const user = userEvent.setup();

    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });
    const gdMedium = makeMedium({
      id: 'gdrive:drv-1',
      medium: 'gdrive',
      group: 'gdrive',
      drive_id: 'drv-1',
      label: 'Media Drive',
      subtitle: 'Media Drive',
      root_path: '/',
    });

    const largeEntries = [
      ...Array.from({ length: 100 }, (_, i) =>
        makeFmEntry({
          id: `dir-${i + 1}`,
          name: `Folder-${String(i + 1).padStart(3, '0')}`,
          path: `/Folder-${String(i + 1).padStart(3, '0')}`,
          is_dir: true,
          media_kind: 'folder',
          size: 0,
        })
      ),
      ...Array.from({ length: 2000 }, (_, i) =>
        makeFmEntry({
          id: `file-${i + 1}`,
          name: `Movie-${String(i + 1).padStart(4, '0')}.mkv`,
          path: `/Movie-${String(i + 1).padStart(4, '0')}.mkv`,
          is_dir: false,
          media_kind: 'video',
          size: (i + 1) * 1024,
        })
      ),
    ];

    installFetchRouter({
      'GET /api/fm/media': () => [gdMedium, localMedium],
      'GET /api/fm/list': (req) => ({
        medium: req.url.includes('medium=gdrive') ? 'gdrive' : 'local',
        drive_id: req.url.includes('medium=gdrive') ? 'drv-1' : '',
        current_path: req.url.includes('medium=gdrive') ? '/' : '/data/strm',
        current_id: req.url.includes('medium=gdrive') ? 'drv-1' : '/data/strm',
        source: req.url.includes('medium=gdrive') ? 'tree' : 'local',
        read_only: false,
        breadcrumbs: [{ name: 'Root', path: '/', id: 'root' }],
        entries: largeEntries,
      }),
    });

    setAppDomainsStateForTest({ tasks: [makeTask()], drives: [makeDrive()] });
    render(
      <ConfirmProvider>
        <FileManagerPanel />
      </ConfirmProvider>
    );

    // Wait for initial virtualized entries and memoized footer counts
    expect(await screen.findByText('Folder-001')).toBeInTheDocument();
    expect(screen.getByText(/共 2100 项（文件夹 100，文件 2000）/)).toBeInTheDocument();

    // DOM row count is bounded to viewport + overscan (far below 2100)
    const renderedRows = document.querySelectorAll('tbody tr[data-index]');
    expect(renderedRows.length).toBeGreaterThan(0);
    expect(renderedRows.length).toBeLessThan(80);

    // Shift-click range selection across rows 0..3 selects 4 items
    const firstRow = screen.getByText('Folder-001').closest('tr')!;
    const fourthRow = screen.getByText('Folder-004').closest('tr')!;
    fireEvent.click(firstRow);
    fireEvent.click(fourthRow, { shiftKey: true });
    expect(screen.getByText('已选 4 项')).toBeInTheDocument();

    // Toggle name sort descending -> Folder-100 moves to top
    await user.click(screen.getByRole('button', { name: '名称' }));
    expect(await screen.findByText('Folder-100')).toBeInTheDocument();

    // Dual-pane mode mounts two virtualized tables, still bounded well below 4200 rows
    await user.click(screen.getByRole('button', { name: /双栏分屏/ }));
    await waitFor(() => {
      expect(screen.getAllByText(/共 2100 项（文件夹 100，文件 2000）/)).toHaveLength(2);
    });
    const dualPaneRows = document.querySelectorAll('tbody tr[data-index]');
    expect(dualPaneRows.length).toBeGreaterThan(0);
    expect(dualPaneRows.length).toBeLessThan(160);
  });

  it('sorts 2,000 and 5,000 entries with the hoisted Intl.Collator preserving zh-Hans-CN numeric case-insensitive order without calling localeCompare', () => {
    const localeCompareSpy = vi.spyOn(String.prototype, 'localeCompare');
    try {
      const sample = [
        makeFmEntry({ id: 'f1', name: 'Episode 10.mkv', is_dir: false }),
        makeFmEntry({ id: 'f2', name: 'episode 2.mkv', is_dir: false }),
        makeFmEntry({ id: 'd1', name: '电影 10', is_dir: true, media_kind: 'folder' }),
        makeFmEntry({ id: 'd2', name: '电影 2', is_dir: true, media_kind: 'folder' }),
        makeFmEntry({ id: 'f3', name: 'Alpha.mkv', is_dir: false }),
        makeFmEntry({ id: 'f4', name: 'beta.mkv', is_dir: false }),
      ];

      const sortedAsc = [...sample].sort((a, b) => compareFmEntries(a, b, 'name', true));
      expect(sortedAsc.map((e) => e.name)).toEqual([
        '电影 2',
        '电影 10',
        'Alpha.mkv',
        'beta.mkv',
        'episode 2.mkv',
        'Episode 10.mkv',
      ]);

      const sortedDesc = [...sample].sort((a, b) => compareFmEntries(a, b, 'name', false));
      expect(sortedDesc.map((e) => e.name)).toEqual([
        '电影 10',
        '电影 2',
        'Episode 10.mkv',
        'episode 2.mkv',
        'beta.mkv',
        'Alpha.mkv',
      ]);

      for (const size of [2000, 5000]) {
        const entries = Array.from({ length: size }, (_, i) => {
          const idx = (i * 7919) % size;
          return makeFmEntry({
            id: `item-${idx}`,
            name: idx % 2 === 0 ? `剧集-${idx}.mkv` : `Episode ${idx}.strm`,
            is_dir: idx < 50,
            media_kind: idx < 50 ? 'folder' : 'video',
          });
        });

        const t0 = performance.now();
        const sorted = [...entries].sort((a, b) => compareFmEntries(a, b, 'name', true));
        const elapsedMs = performance.now() - t0;

        // Verify directories come first and collator order is monotonic within each group
        expect(sorted[0].is_dir).toBe(true);
        expect(sorted[49].is_dir).toBe(true);
        expect(sorted[50].is_dir).toBe(false);
        for (let i = 1; i < 50; i += 1) {
          expect(
            FILE_NAME_COLLATOR.compare(sorted[i - 1].name, sorted[i].name)
          ).toBeLessThanOrEqual(0);
        }
        for (let i = 51; i < sorted.length; i += 1) {
          expect(
            FILE_NAME_COLLATOR.compare(sorted[i - 1].name, sorted[i].name)
          ).toBeLessThanOrEqual(0);
        }
        // Sanity check: hoisted collator stays far faster than per-call localeCompare
        expect(elapsedMs).toBeLessThan(500);
      }

      expect(localeCompareSpy).not.toHaveBeenCalled();
    } finally {
      localeCompareSpy.mockRestore();
    }
  });

  it('mounts fewer than 60 rows for 2,000 entries, updates visible rows on scroll, renders strm targets, and defers local filtering', async () => {
    const user = userEvent.setup();
    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });

    const entries = [
      ...Array.from({ length: 100 }, (_, i) =>
        makeFmEntry({
          id: `dir-${i + 1}`,
          name: `Dir-${String(i + 1).padStart(3, '0')}`,
          path: `/data/strm/Dir-${String(i + 1).padStart(3, '0')}`,
          is_dir: true,
          media_kind: 'folder',
          size: 0,
        })
      ),
      ...Array.from({ length: 1900 }, (_, i) =>
        makeFmEntry({
          id: `strm-${i + 1}`,
          name: `Show-${String(i + 1).padStart(4, '0')}.strm`,
          path: `/data/strm/Show-${String(i + 1).padStart(4, '0')}.strm`,
          is_dir: false,
          media_kind: 'strm',
          size: 128,
          strm_target: `https://media.local/shows/${i + 1}.mkv`,
        })
      ),
    ];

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
        entries,
      }),
    });

    setAppDomainsStateForTest({ tasks: [makeTask()], drives: [makeDrive()] });
    render(
      <ConfirmProvider>
        <FileManagerPanel />
      </ConfirmProvider>
    );

    expect(await screen.findByText('Dir-001')).toBeInTheDocument();
    expect(screen.getByText(/共 2000 项（文件夹 100，文件 1900）/)).toBeInTheDocument();

    const initialRows = document.querySelectorAll('tbody tr[data-index]');
    expect(initialRows.length).toBeGreaterThan(0);
    expect(initialRows.length).toBeLessThan(60);

    // Scroll down into the .strm entries region and verify visible rows update cleanly
    const scrollContainer = document.querySelector('table')!.parentElement as HTMLDivElement;
    Object.defineProperty(scrollContainer, 'scrollTop', {
      value: 12000,
      writable: true,
      configurable: true,
    });
    fireEvent.scroll(scrollContainer);

    await waitFor(() => {
      expect(screen.queryByText('Dir-001')).not.toBeInTheDocument();
    });
    const scrolledRows = document.querySelectorAll('tbody tr[data-index]');
    expect(scrolledRows.length).toBeGreaterThan(0);
    expect(scrolledRows.length).toBeLessThan(60);

    // Local filter narrows entries and updates footer counts
    const filterInput = screen.getByLabelText('过滤当前目录');
    await user.type(filterInput, 'Show-1899');
    expect(await screen.findByText('Show-1899.strm')).toBeInTheDocument();
    expect(screen.getByText('→ https://media.local/shows/1899.mkv')).toBeInTheDocument();
    expect(screen.getByText(/共 1 项（文件夹 0，文件 1）/)).toBeInTheDocument();
  });

  it('does not re-render unaffected FilePaneRow instances when toggling a single row checkbox', async () => {
    const user = userEvent.setup();
    const onActivatePane = vi.fn();
    const onLocationChange = vi.fn();
    const onDragPayloadChange = vi.fn();
    const onAnyPaneShouldReload = vi.fn();
    const onMediaChanged = vi.fn().mockResolvedValue(undefined);
    const noopMeasure = vi.fn();

    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });

    const rowRenderCounts: Record<string, number> = {};
    const entries = Array.from({ length: 5 }, (_, i) =>
      makeFmEntry({
        id: `row-${i}`,
        name: `Movie-${i + 1}.mkv`,
        path: `/data/strm/Movie-${i + 1}.mkv`,
        size: (i + 1) * 1024,
      })
    );

    installFetchRouter({
      'GET /api/fm/list': () => ({
        medium: 'local',
        drive_id: '',
        current_path: '/data/strm',
        current_id: '/data/strm',
        source: 'local',
        read_only: false,
        breadcrumbs: [{ name: '本地 STRM', path: '/data/strm', id: '/data/strm' }],
        entries,
      }),
    });

    function RowMemoHarness() {
      const ctrl = useFilePaneState({
        paneId: 'left',
        isActivePane: true,
        onActivatePane,
        media: [localMedium],
        initialMediumId: localMedium.id,
        compact: false,
        peerLocation: null,
        dragPayload: null,
        onDragPayloadChange,
        reloadSignal: 0,
        onLocationChange,
        onAnyPaneShouldReload,
        onMediaChanged,
      });

      const trackedEntries = useMemo(
        () =>
          ctrl.displayedEntries.map(
            (entry) =>
              new Proxy(entry, {
                get(target, prop, receiver) {
                  if (prop === 'size') {
                    rowRenderCounts[target.id] = (rowRenderCounts[target.id] ?? 0) + 1;
                  }
                  return Reflect.get(target, prop, receiver);
                },
              })
          ),
        [ctrl.displayedEntries]
      );

      const showGlobalPath = Boolean(ctrl.globalResults);
      const viewFlags = useMemo(
        () => ({
          compact: false,
          readOnly: ctrl.readOnly,
          isGdrive: ctrl.isGdrive,
          busyAction: ctrl.busyAction,
          showGlobalPath,
        }),
        [ctrl.readOnly, ctrl.isGdrive, ctrl.busyAction, showGlobalPath]
      );

      const handlers = useMemo(
        () => ({
          measureElement: noopMeasure,
          onRowSelect: ctrl.handleRowSelect,
          onOpenEntry: ctrl.handleOpenEntry,
          onStartRename: ctrl.handleStartRename,
          onDeleteEntry: ctrl.handleDelete,
          onOpenRowContextMenu: ctrl.openRowContextMenu,
          onOpenRowContextMenuFromElement: ctrl.openRowContextMenuFromElement,
          onCloseContextMenu: ctrl.closeContextMenu,
          onRowDragStart: ctrl.handleRowDragStart,
          onRowDragEnd: ctrl.handleRowDragEnd,
          onDragOverTarget: ctrl.handleDragOverTarget,
          onClearDropHighlight: ctrl.clearDropHighlightForKey,
          onDropOnTarget: ctrl.handleDropOnTarget,
        }),
        [
          ctrl.handleRowSelect,
          ctrl.handleOpenEntry,
          ctrl.handleStartRename,
          ctrl.handleDelete,
          ctrl.openRowContextMenu,
          ctrl.openRowContextMenuFromElement,
          ctrl.closeContextMenu,
          ctrl.handleRowDragStart,
          ctrl.handleRowDragEnd,
          ctrl.handleDragOverTarget,
          ctrl.clearDropHighlightForKey,
          ctrl.handleDropOnTarget,
        ]
      );

      return (
        <table>
          <tbody>
            {trackedEntries.map((entry, idx) => (
              <FilePaneRow
                key={entry.id}
                idx={idx}
                entry={entry}
                checked={ctrl.selectedIds.has(entry.id)}
                isDropFolder={false}
                isMenuOpen={false}
                viewFlags={viewFlags}
                handlers={handlers}
              />
            ))}
          </tbody>
        </table>
      );
    }

    render(
      <ConfirmProvider>
        <RowMemoHarness />
      </ConfirmProvider>
    );

    expect(await screen.findByText('Movie-1.mkv')).toBeInTheDocument();
    const beforeCounts = { ...rowRenderCounts };
    expect(beforeCounts['row-0']).toBeGreaterThan(0);

    await user.click(screen.getByRole('checkbox', { name: '选择 Movie-1.mkv' }));

    expect(screen.getByRole('checkbox', { name: '选择 Movie-1.mkv' })).toBeChecked();
    expect(rowRenderCounts['row-0']).toBe(beforeCounts['row-0'] + 1);
    expect(rowRenderCounts['row-1']).toBe(beforeCounts['row-1']);
    expect(rowRenderCounts['row-2']).toBe(beforeCounts['row-2']);
    expect(rowRenderCounts['row-3']).toBe(beforeCounts['row-3']);
    expect(rowRenderCounts['row-4']).toBe(beforeCounts['row-4']);
  });

  it('memoizes FileManagerPanel against unrelated parent re-renders when tasks and drives are unchanged', async () => {
    const user = userEvent.setup();
    const tasks = [makeTask()];
    const rawDrives = [makeDrive()];
    let panelRenderReads = 0;
    const trackedDrives = new Proxy(rawDrives, {
      get(target, prop, receiver) {
        if (prop === 'length') {
          panelRenderReads += 1;
        }
        return Reflect.get(target, prop, receiver);
      },
    });
    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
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
        entries: [makeFmEntry({ id: 'f1', name: 'Matrix.mkv', path: '/data/strm/Matrix.mkv' })],
      }),
    });

    setAppDomainsStateForTest({ tasks, drives: trackedDrives });
    function ParentHarness() {
      const [tick, setTick] = useState(0);
      return (
        <div>
          <button type="button" onClick={() => setTick((n) => n + 1)}>
            unrelated-tick-{tick}
          </button>
          <FileManagerPanel />
        </div>
      );
    }

    render(
      <ConfirmProvider>
        <ParentHarness />
      </ConfirmProvider>
    );

    expect(await screen.findByText('Matrix.mkv')).toBeInTheDocument();
    const baselineReads = panelRenderReads;
    expect(baselineReads).toBeGreaterThan(0);

    await user.click(screen.getByRole('button', { name: 'unrelated-tick-0' }));
    await user.click(screen.getByRole('button', { name: 'unrelated-tick-1' }));

    expect(screen.getByRole('button', { name: 'unrelated-tick-2' })).toBeInTheDocument();
    expect(panelRenderReads).toBe(baselineReads);
  });

  it('renders only one visible FloatingActionDock for the active pane in dual-pane mode and switches on pane focus', async () => {
    const user = userEvent.setup();

    const localMedium = makeMedium({
      id: 'local:/data/strm',
      medium: 'local',
      group: 'local',
      drive_id: '',
      label: '本地 STRM',
      subtitle: '/data/strm',
      root_path: '/data/strm',
    });
    const gdMedium = makeMedium({
      id: 'gdrive:drv-1',
      medium: 'gdrive',
      group: 'gdrive',
      drive_id: 'drv-1',
      label: 'Media Drive',
      subtitle: 'Media Drive',
      root_path: '/',
    });

    const leftEntry = makeFmEntry({
      id: 'gd-file-1',
      name: 'LeftMovie.mkv',
      path: '/LeftMovie.mkv',
    });
    const rightEntryA = makeFmEntry({
      id: 'local-file-1',
      name: 'RightShow01.strm',
      path: '/data/strm/RightShow01.strm',
    });
    const rightEntryB = makeFmEntry({
      id: 'local-file-2',
      name: 'RightShow02.strm',
      path: '/data/strm/RightShow02.strm',
    });

    installFetchRouter({
      'GET /api/fm/media': () => [gdMedium, localMedium],
      'GET /api/fm/list': (req) => {
        if (req.url.includes('medium=gdrive')) {
          return {
            medium: 'gdrive',
            drive_id: 'drv-1',
            current_path: '/',
            current_id: 'drv-1',
            source: 'tree',
            read_only: false,
            breadcrumbs: [{ name: 'Media Drive', path: '/', id: 'drv-1' }],
            entries: [leftEntry],
          };
        }
        return {
          medium: 'local',
          drive_id: '',
          current_path: '/data/strm',
          current_id: '/data/strm',
          source: 'local',
          read_only: false,
          breadcrumbs: [{ name: '本地 STRM', path: '/data/strm', id: '/data/strm' }],
          entries: [rightEntryA, rightEntryB],
        };
      },
    });

    setAppDomainsStateForTest({ tasks: [makeTask()], drives: [makeDrive()] });
    render(
      <ConfirmProvider>
        <FileManagerPanel />
      </ConfirmProvider>
    );

    expect(await screen.findByText('LeftMovie.mkv')).toBeInTheDocument();

    // Switch to dual-pane mode
    await user.click(screen.getByRole('button', { name: /双栏分屏/ }));
    expect(await screen.findByText('RightShow01.strm')).toBeInTheDocument();

    // Select 1 item in left pane -> only left pane dock is visible
    await user.click(screen.getByRole('checkbox', { name: '选择 LeftMovie.mkv' }));
    let docks = screen.getAllByRole('region', { name: /已选文件批量操作/ });
    expect(docks).toHaveLength(1);
    expect(docks[0]).toHaveAttribute('aria-label', '左侧已选文件批量操作');
    expect(docks[0]).toHaveTextContent('已选 1 项');

    // Select 2 items in right pane -> right pane becomes active, only right pane dock is visible
    await user.click(screen.getByRole('checkbox', { name: '选择 RightShow01.strm' }));
    await user.click(screen.getByRole('checkbox', { name: '选择 RightShow02.strm' }));
    docks = screen.getAllByRole('region', { name: /已选文件批量操作/ });
    expect(docks).toHaveLength(1);
    expect(docks[0]).toHaveAttribute('aria-label', '右侧已选文件批量操作');
    expect(docks[0]).toHaveTextContent('已选 2 项');

    // Activate left pane again -> dock switches back to left pane selection
    await user.click(screen.getByText('LeftMovie.mkv'));
    docks = screen.getAllByRole('region', { name: /已选文件批量操作/ });
    expect(docks).toHaveLength(1);
    expect(docks[0]).toHaveAttribute('aria-label', '左侧已选文件批量操作');
    expect(docks[0]).toHaveTextContent('已选 1 项');
  });

  it('exposes aria-sort on desktop sortable column headers and aria-pressed on mobile sort controls', () => {
    const entries = [makeFmEntry({ id: 'f1', name: 'Alpha.mkv' })];
    const { rerender } = render(
      <FilePaneProvider
        ctrl={makeController({
          displayedEntries: entries,
          sortKey: 'name',
          sortAsc: true,
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );

    const nameHeader = screen.getByRole('button', { name: '名称' }).closest('th');
    const sizeHeader = screen.getByRole('button', { name: '大小' }).closest('th');
    const timeHeader = screen.getByRole('button', { name: '修改时间' }).closest('th');
    expect(nameHeader).toHaveAttribute('aria-sort', 'ascending');
    expect(sizeHeader).toHaveAttribute('aria-sort', 'none');
    expect(timeHeader).toHaveAttribute('aria-sort', 'none');

    rerender(
      <FilePaneProvider
        ctrl={makeController({
          displayedEntries: entries,
          sortKey: 'size',
          sortAsc: false,
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );

    expect(screen.getByRole('button', { name: '名称' }).closest('th')).toHaveAttribute(
      'aria-sort',
      'none'
    );
    expect(screen.getByRole('button', { name: '大小' }).closest('th')).toHaveAttribute(
      'aria-sort',
      'descending'
    );

    rerender(
      <FilePaneProvider
        ctrl={makeController({
          displayedEntries: entries,
          sortKey: 'size',
          sortAsc: false,
        })}
      >
        <TableMobileHeader />
      </FilePaneProvider>
    );

    expect(screen.getByRole('button', { name: '大小' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: '大小' })).toHaveAttribute(
      'aria-description',
      '当前降序'
    );
    expect(screen.getByRole('button', { name: '名称' })).toHaveAttribute('aria-pressed', 'false');
    expect(screen.getByRole('button', { name: '名称' })).not.toHaveAttribute('aria-description');
    expect(screen.getByRole('button', { name: '修改时间' })).toHaveAttribute(
      'aria-pressed',
      'false'
    );
  });

  it('announces loading skeleton and drag-drop banner via polite status regions', () => {
    const { rerender } = render(
      <FilePaneProvider ctrl={makeController({ loading: true, displayedEntries: [] })}>
        <FilePaneTable />
      </FilePaneProvider>
    );

    const loadingStatus = screen.getByRole('status');
    expect(loadingStatus).toHaveAttribute('aria-live', 'polite');
    expect(loadingStatus).toHaveTextContent('正在加载目录列表');

    rerender(
      <FilePaneProvider
        ctrl={makeController({
          dropHighlight: {
            targetKey: '__pane__',
            label: '移动到 /data/strm',
            action: 'move',
            sameStore: true,
            forbidden: false,
          },
        })}
      >
        <FilePaneTable />
      </FilePaneProvider>
    );

    const dropStatus = screen.getByRole('status');
    expect(dropStatus).toHaveAttribute('aria-live', 'polite');
    expect(dropStatus).toHaveTextContent('移动到 /data/strm');
  });
});
