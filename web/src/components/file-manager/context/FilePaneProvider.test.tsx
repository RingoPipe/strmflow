import { render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { FilePaneController } from '../hooks/useFilePaneState';
import { FilePaneProvider } from './FilePaneProvider';
import {
  useFilePaneDnd,
  useFilePaneMeta,
  useFilePaneModalsContext,
  useFilePaneNavigation,
  useFilePaneSearch,
  useFilePaneSelectionContext,
  type FilePaneDndSlice,
  type FilePaneMetaSlice,
  type FilePaneModalsSlice,
  type FilePaneNavigationSlice,
  type FilePaneSearchSlice,
  type FilePaneSelectionSlice,
} from './filePaneContext';

function makeController(overrides: Partial<FilePaneController> = {}): FilePaneController {
  return {
    paneId: 'left',
    paneLabel: '左窗格',
    isActivePane: true,
    onActivatePane: vi.fn(),
    media: [],
    tasks: [],
    compact: false,
    peerLocation: null,
    onAnyPaneShouldReload: vi.fn(),
    onMediaChanged: vi.fn(),
    onOpenAddRoot: vi.fn(),
    selectedMediumId: 'local:/data/strm',
    setSelectedMediumId: vi.fn(),
    activeMedium: null,
    readOnly: false,
    isGdrive: false,
    localMedia: [],
    mountMedia: [],
    gdriveMedia: [],
    canTransferToPeer: false,
    suggestedLocalOutputDir: '/data/strm',
    handleRemoveCustomRoot: vi.fn(),
    listing: null,
    loading: false,
    error: '',
    isMissingRoot: false,
    initializingRoot: false,
    liveMode: false,
    setLiveMode: vi.fn(),
    editingPath: false,
    setEditingPath: vi.fn(),
    pathDraft: '/data/strm',
    setPathDraft: vi.fn(),
    loadDirectory: vi.fn(),
    refreshCurrent: vi.fn(),
    handleInitMissingRoot: vi.fn(),
    handleGoParent: vi.fn(),
    handleOpenEntry: vi.fn(),
    handleNotifyRefresh: vi.fn(),
    searchMode: 'local',
    setSearchMode: vi.fn(),
    searchInput: '',
    setSearchInput: vi.fn(),
    deferredSearchInput: '',
    globalResults: null,
    setGlobalResults: vi.fn(),
    searchingGlobal: false,
    handleGlobalSearch: vi.fn(),
    kindFilter: 'all',
    setKindFilter: vi.fn(),
    sortKey: 'name',
    sortAsc: true,
    toggleSort: vi.fn(),
    displayedEntries: [],
    entryCounts: { all: 0, dir: 0, strm: 0, video: 0, other: 0 },
    selectedIds: new Set<string>(),
    setSelectedIds: vi.fn(),
    selectedItems: [],
    anchorIdxRef: { current: null },
    ctxMenu: null,
    ctxMenuRef: { current: null },
    toggleSelectAll: vi.fn(),
    handleRowSelect: vi.fn(),
    closeContextMenu: vi.fn(),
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
    handleStartRename: vi.fn(),
    handleMkdir: vi.fn(),
    handleSingleRename: vi.fn(),
    handleDelete: vi.fn(),
    handleDownloadDirect: vi.fn(),
    handleDownloadArchive: vi.fn(),
    handleTransferSelectedTo: vi.fn(),
    handleCopyPath: vi.fn(),
    dragPayload: null,
    dropHighlight: null,
    setDropHighlight: vi.fn(),
    clearDropHighlightForKey: vi.fn(),
    handleRowDragStart: vi.fn(),
    handleRowDragEnd: vi.fn(),
    handleDragOverTarget: vi.fn(),
    handleDropOnTarget: vi.fn(),
    ...overrides,
  } as unknown as FilePaneController;
}

interface CapturedSlices {
  meta: FilePaneMetaSlice;
  navigation: FilePaneNavigationSlice;
  search: FilePaneSearchSlice;
  selection: FilePaneSelectionSlice;
  modals: FilePaneModalsSlice;
  dnd: FilePaneDndSlice;
}

describe('FilePaneProvider', () => {
  it('provides all six slices and preserves referential stability for unchanged slices', () => {
    const snapshots: CapturedSlices[] = [];

    function Consumer() {
      const meta = useFilePaneMeta();
      const navigation = useFilePaneNavigation();
      const search = useFilePaneSearch();
      const selection = useFilePaneSelectionContext();
      const modals = useFilePaneModalsContext();
      const dnd = useFilePaneDnd();
      snapshots.push({ meta, navigation, search, selection, modals, dnd });
      return (
        <div data-testid="summary">
          {meta.paneLabel}:{navigation.pathDraft}:{search.searchInput}:{String(modals.showMkdir)}
        </div>
      );
    }

    const baseCtrl = makeController();
    const { rerender } = render(
      <FilePaneProvider ctrl={baseCtrl}>
        <Consumer />
      </FilePaneProvider>
    );

    expect(screen.getByTestId('summary')).toHaveTextContent('左窗格:/data/strm::false');
    expect(snapshots).toHaveLength(1);
    expect(snapshots[0].meta.paneId).toBe('left');
    expect(snapshots[0].selection.selectedItems).toEqual([]);
    expect(snapshots[0].dnd.dragPayload).toBeNull();

    const updatedCtrl = { ...baseCtrl, searchInput: 'avatar' } as FilePaneController;
    rerender(
      <FilePaneProvider ctrl={updatedCtrl}>
        <Consumer />
      </FilePaneProvider>
    );

    expect(screen.getByTestId('summary')).toHaveTextContent('左窗格:/data/strm:avatar:false');
    expect(snapshots).toHaveLength(2);
    expect(snapshots[1].search).not.toBe(snapshots[0].search);
    expect(snapshots[1].search.searchInput).toBe('avatar');
    expect(snapshots[1].meta).toBe(snapshots[0].meta);
    expect(snapshots[1].navigation).toBe(snapshots[0].navigation);
    expect(snapshots[1].selection).toBe(snapshots[0].selection);
    expect(snapshots[1].modals).toBe(snapshots[0].modals);
    expect(snapshots[1].dnd).toBe(snapshots[0].dnd);
  });

  it('throws when a context hook is called outside FilePaneProvider', () => {
    const consoleSpy = vi.spyOn(console, 'error').mockImplementation(() => {});

    function OrphanConsumer() {
      useFilePaneMeta();
      return null;
    }

    expect(() => render(<OrphanConsumer />)).toThrow(
      'useFilePaneMeta must be used within FilePaneProvider'
    );
    consoleSpy.mockRestore();
  });
});
