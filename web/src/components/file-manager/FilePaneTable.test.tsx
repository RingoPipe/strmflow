import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeFmEntry, makeMedium } from '../../test/fixtures';
import type { FmEntry } from '../../types/filemanager';
import type { FilePaneController } from './hooks/useFilePaneState';
import { FilePaneTable } from './FilePaneTable';
import { FilePaneProvider } from './context/FilePaneProvider';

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
    loadDirectory: vi.fn().mockResolvedValue(undefined),
    refreshCurrent: vi.fn().mockResolvedValue(undefined),
    handleInitMissingRoot: vi.fn().mockResolvedValue(undefined),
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
});
