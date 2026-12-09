import React, { useCallback, useDeferredValue, useEffect, useMemo, useRef, useState } from 'react';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types';
import { api, isAbortError } from '../../../api';
import { useDragDropController } from './useDragDropController';
import { useFilePaneActions } from './useFilePaneActions';
import type {
  ContextMenuState,
  FilePaneProps,
  SortKey,
} from '../fileManagerTypes';
import { getErrorMessage } from '../../../utils/error';

export const FILE_NAME_COLLATOR = new Intl.Collator('zh-Hans-CN', {
  numeric: true,
  sensitivity: 'base',
});

export function compareFmEntries(
  a: FmEntry,
  b: FmEntry,
  sortKey: SortKey,
  sortAsc: boolean
): number {
  if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
  let cmp = 0;
  if (sortKey === 'name') {
    cmp = FILE_NAME_COLLATOR.compare(a.name, b.name);
  } else if (sortKey === 'size') {
    cmp = a.size - b.size;
  } else {
    cmp = a.modified_time - b.modified_time;
  }
  return sortAsc ? cmp : -cmp;
}

export function useFilePaneState(props: FilePaneProps) {
  const {
    paneId,
    paneLabel,
    isActivePane,
    onActivatePane,
    media,
    tasks,
    initialMediumId,
    compact,
    peerLocation,
    dragPayload,
    onDragPayloadChange,
    reloadSignal,
    onLocationChange,
    onAnyPaneShouldReload,
    onMediaChanged,
    onOpenAddRoot,
    notify,
  } = props;

  const [selectedMediumId, setSelectedMediumId] = useState(initialMediumId);
  const activeMedium = useMemo(
    () => media.find((m) => m.id === selectedMediumId) || media[0] || null,
    [media, selectedMediumId]
  );

  useEffect(() => {
    if (!selectedMediumId && media.length > 0) {
      setSelectedMediumId(initialMediumId || media[0].id);
    } else if (selectedMediumId && media.length > 0 && !media.some((m) => m.id === selectedMediumId)) {
      setSelectedMediumId(media[0].id);
    }
  }, [media, selectedMediumId, initialMediumId]);

  const [listing, setListing] = useState<FmListResp | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [initializingRoot, setInitializingRoot] = useState(false);
  const [liveMode, setLiveMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const selectedIdsRef = useRef<Set<string>>(selectedIds);
  selectedIdsRef.current = selectedIds;
  const anchorIdxRef = useRef<number | null>(null);
  const loadDirAbortRef = useRef<AbortController | null>(null);
  const searchAbortRef = useRef<AbortController | null>(null);

  const isMissingRoot = Boolean(
    activeMedium && activeMedium.medium === 'local' && activeMedium.exists === false
  );

  useEffect(() => {
    return () => {
      loadDirAbortRef.current?.abort();
      searchAbortRef.current?.abort();
    };
  }, []);

  const [searchMode, setSearchMode] = useState<'local' | 'global'>('local');
  const [searchInput, setSearchInput] = useState('');
  const deferredSearchInput = useDeferredValue(searchInput);
  const [kindFilter, setKindFilter] = useState('all');
  const [globalResults, setGlobalResults] = useState<{
    query: string;
    truncated: boolean;
    entries: FmEntry[];
  } | null>(null);
  const [searchingGlobal, setSearchingGlobal] = useState(false);

  const [sortKey, setSortKey] = useState<SortKey>('name');
  const [sortAsc, setSortAsc] = useState(true);

  const [editingPath, setEditingPath] = useState(false);
  const [pathDraft, setPathDraft] = useState('');

  // Context menu & Drag-over visuals
  const [ctxMenu, setCtxMenu] = useState<ContextMenuState | null>(null);
  const ctxMenuRef = useRef<HTMLDivElement | null>(null);
  const ctxMenuTriggerRef = useRef<HTMLElement | null>(null);

  // Modals state
  const [showMkdir, setShowMkdir] = useState(false);
  const [mkdirName, setMkdirName] = useState('');
  const [mkdirBusy, setMkdirBusy] = useState(false);

  const [renameTarget, setRenameTarget] = useState<FmEntry | null>(null);
  const [renameDraft, setRenameDraft] = useState('');
  const [renameBusy, setRenameBusy] = useState(false);

  const [previewTarget, setPreviewTarget] = useState<FmEntry | null>(null);
  const [showBatchRename, setShowBatchRename] = useState(false);
  const [transferAction, setTransferAction] = useState<'copy' | 'move' | null>(null);
  const [showSyncModal, setShowSyncModal] = useState(false);
  const [showCompareStrm, setShowCompareStrm] = useState(false);
  const [showLocalOrganize, setShowLocalOrganize] = useState(false);
  const [busyAction, setBusyAction] = useState(false);

  const anyModalOpen = Boolean(
    showMkdir ||
      renameTarget ||
      previewTarget ||
      showBatchRename ||
      transferAction ||
      showSyncModal ||
      showCompareStrm ||
      showLocalOrganize
  );

  // Clear drop highlight whenever drag finishes globally


  const closeContextMenu = useCallback((restoreFocus = false) => {
    setCtxMenu(null);
    const trigger = ctxMenuTriggerRef.current;
    ctxMenuTriggerRef.current = null;
    if (restoreFocus && trigger && trigger.isConnected) {
      trigger.focus();
    }
  }, []);

  // Move focus to the first menuitem when context menu opens
  useEffect(() => {
    if (!ctxMenu) return;
    const firstItem = ctxMenuRef.current?.querySelector<HTMLElement>('[role="menuitem"]');
    firstItem?.focus();
  }, [ctxMenu]);

  // Dismiss context menu on outside click / scroll / escape
  useEffect(() => {
    if (!ctxMenu) return;
    const onDown = (e: MouseEvent) => {
      const target = e.target as Node | null;
      if (ctxMenuRef.current && target && ctxMenuRef.current.contains(target)) return;
      if (
        ctxMenuTriggerRef.current?.dataset.ctxMenuTrigger === 'true' &&
        target &&
        ctxMenuTriggerRef.current.contains(target)
      ) {
        return;
      }
      closeContextMenu(false);
    };
    const onScroll = () => closeContextMenu(false);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        closeContextMenu(true);
      }
    };
    window.addEventListener('mousedown', onDown, true);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown, true);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('keydown', onKey);
    };
  }, [ctxMenu, closeContextMenu]);

  const loadDirectory = useCallback(
    async (
      m: FmStorageMedium,
      opts?: { path?: string; folderId?: string; live?: boolean }
    ) => {
      loadDirAbortRef.current?.abort();
      setGlobalResults(null);
      setSelectedIds(new Set());
      anchorIdxRef.current = null;

      if (m.medium === 'local' && m.exists === false) {
        loadDirAbortRef.current = null;
        setListing(null);
        setError('');
        setLoading(false);
        setPathDraft(m.root_path);
        onLocationChange(null);
        return;
      }

      const ctrl = new AbortController();
      loadDirAbortRef.current = ctrl;
      setLoading(true);
      setError('');
      try {
        const useLive = m.medium === 'gdrive' ? Boolean(opts?.live ?? liveMode) : false;
        const resp = await api.fmList(
          {
            medium: m.medium,
            drive_id: m.drive_id,
            path: m.medium === 'local' ? opts?.path ?? m.root_path : '',
            folder_id: m.medium === 'gdrive' ? opts?.folderId ?? '' : '',
            live: useLive,
          },
          { signal: ctrl.signal }
        );
        if (loadDirAbortRef.current !== ctrl) return;
        setListing(resp);
        setPathDraft(resp.current_path);
        onLocationChange({
          mediumId: m.id,
          medium: m.medium,
          driveId: m.drive_id,
          path: resp.current_path,
          folderId: resp.current_id,
          readOnly: resp.read_only,
        });
      } catch (e: unknown) {
        if (isAbortError(e)) return;
        if (loadDirAbortRef.current === ctrl) {
          setError(getErrorMessage(e, '加载目录失败'));
        }
      } finally {
        if (loadDirAbortRef.current === ctrl) {
          setLoading(false);
        }
      }
    },
    [liveMode, onLocationChange]
  );

  // Reload when active medium switches or its existence changes
  useEffect(() => {
    if (activeMedium) {
      setLiveMode(false);
      setSearchInput('');
      setSearchMode('local');
      setGlobalResults(null);
      void loadDirectory(activeMedium, {
        path: activeMedium.medium === 'local' ? activeMedium.root_path : '',
        folderId: '',
        live: false,
      });
    }
  }, [activeMedium?.id, activeMedium?.exists]);

  // Reload when signaled by peer/self transfer
  useEffect(() => {
    if (reloadSignal > 0 && activeMedium && listing) {
      void loadDirectory(activeMedium, {
        path: listing.current_path,
        folderId: listing.current_id,
        live: false,
      });
    }
  }, [reloadSignal]);

  const refreshCurrent = useCallback(
    async (forceLive = false) => {
      if (!activeMedium) return;
      if (activeMedium.medium === 'local' && activeMedium.exists === false) {
        await onMediaChanged();
        return;
      }
      await loadDirectory(activeMedium, {
        path: listing?.current_path || activeMedium.root_path,
        folderId: listing?.current_id || '',
        live: forceLive || liveMode,
      });
      if (forceLive) {
        notify('info', '已通过 Google Drive API 实时同步当前目录');
      }
    },
    [activeMedium, listing, liveMode, loadDirectory, onMediaChanged, notify]
  );

  const handleInitMissingRoot = useCallback(async () => {
    if (!activeMedium || activeMedium.medium !== 'local') return;
    setInitializingRoot(true);
    try {
      await api.fmInitRoot(activeMedium.root_path);
      notify('success', `已创建本地目录：${activeMedium.root_path}`);
      await onMediaChanged();
    } catch (e: unknown) {
      notify('error', getErrorMessage(e, '初始化本地目录失败'));
    } finally {
      setInitializingRoot(false);
    }
  }, [activeMedium, notify, onMediaChanged]);

  const handleGlobalSearch = async (e?: React.FormEvent) => {
    if (e) e.preventDefault();
    if (!activeMedium || isMissingRoot) return;
    const q = searchInput.trim();
    if (!q) {
      searchAbortRef.current?.abort();
      setGlobalResults(null);
      return;
    }
    searchAbortRef.current?.abort();
    const ctrl = new AbortController();
    searchAbortRef.current = ctrl;
    setSearchingGlobal(true);
    setSelectedIds(new Set());
    anchorIdxRef.current = null;
    try {
      const res = await api.fmSearch(
        {
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          root_path: listing?.current_path || activeMedium.root_path,
          q,
          kind: kindFilter,
          limit: 200,
        },
        { signal: ctrl.signal }
      );
      if (searchAbortRef.current !== ctrl) return;
      setGlobalResults({
        query: res.query,
        truncated: res.truncated,
        entries: res.entries,
      });
    } catch (err: unknown) {
      if (isAbortError(err)) return;
      notify('error', getErrorMessage(err, '全局搜索失败'));
    } finally {
      if (searchAbortRef.current === ctrl) {
        setSearchingGlobal(false);
      }
    }
  };

  const displayedEntries = useMemo(() => {
    const raw = globalResults ? globalResults.entries : listing?.entries || [];
    const q = !globalResults && searchMode === 'local' ? deferredSearchInput.trim().toLowerCase() : '';
    const filtered = raw.filter((it) => {
      if (kindFilter !== 'all' && it.media_kind !== kindFilter) return false;
      if (q && !it.name.toLowerCase().includes(q) && !it.path.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
    return [...filtered].sort((a, b) => compareFmEntries(a, b, sortKey, sortAsc));
  }, [globalResults, listing, searchMode, deferredSearchInput, kindFilter, sortKey, sortAsc]);

  const displayedEntriesRef = useRef<FmEntry[]>(displayedEntries);
  displayedEntriesRef.current = displayedEntries;

  const entryCounts = useMemo(() => {
    let folders = 0;
    let files = 0;
    for (const entry of displayedEntries) {
      if (entry.is_dir) folders += 1;
      else files += 1;
    }
    return {
      total: displayedEntries.length,
      folders,
      files,
    };
  }, [displayedEntries]);

  const selectedItems = useMemo(
    () => displayedEntries.filter((e) => selectedIds.has(e.id)),
    [displayedEntries, selectedIds]
  );

  const readOnly = Boolean(listing?.read_only || activeMedium?.read_only);
  const isGdrive = activeMedium?.medium === 'gdrive';

  const toggleSort = (key: SortKey) => {
    if (sortKey === key) setSortAsc(!sortAsc);
    else {
      setSortKey(key);
      setSortAsc(key === 'name');
    }
  };

  const toggleSelectAll = useCallback(() => {
    if (selectedIds.size === displayedEntries.length && displayedEntries.length > 0) {
      setSelectedIds(new Set());
      anchorIdxRef.current = null;
    } else {
      setSelectedIds(new Set(displayedEntries.map((e) => e.id)));
      anchorIdxRef.current = displayedEntries.length > 0 ? 0 : null;
    }
  }, [displayedEntries, selectedIds.size]);

  // Windows Explorer style row selection (Click / Ctrl+Click / Shift+Click)
  const handleRowSelect = useCallback(
    (
      idx: number,
      entry: FmEntry,
      ev: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean },
      fromCheckbox = false
    ) => {
      onActivatePane();
      const isCtrl = ev.ctrlKey || ev.metaKey;
      const isShift = ev.shiftKey;
      const currentEntries = displayedEntriesRef.current;

      if (isShift && anchorIdxRef.current !== null && currentEntries.length > 0) {
        const start = Math.min(anchorIdxRef.current, idx);
        const end = Math.max(anchorIdxRef.current, idx);
        const rangeIds = currentEntries.slice(start, end + 1).map((e) => e.id);
        if (isCtrl || fromCheckbox) {
          setSelectedIds((prev) => {
            const next = new Set(prev);
            rangeIds.forEach((id) => next.add(id));
            return next;
          });
        } else {
          setSelectedIds(new Set(rangeIds));
        }
        return;
      }

      if (isCtrl || fromCheckbox) {
        setSelectedIds((prev) => {
          const next = new Set(prev);
          if (next.has(entry.id)) next.delete(entry.id);
          else next.add(entry.id);
          return next;
        });
        anchorIdxRef.current = idx;
        return;
      }

      // Plain left-click on row: select single item & update anchor
      setSelectedIds(new Set([entry.id]));
      anchorIdxRef.current = idx;
    },
    [onActivatePane]
  );

  const handleStartRename = useCallback((entry: FmEntry) => {
    setRenameTarget(entry);
    setRenameDraft(entry.name);
  }, []);

  const handleOpenEntry = useCallback(
    (entry: FmEntry) => {
      if (!activeMedium) return;
      if (entry.is_dir) {
        void loadDirectory(activeMedium, {
          path: entry.path,
          folderId: entry.id,
        });
      } else {
        setPreviewTarget(entry);
      }
    },
    [activeMedium, loadDirectory]
  );

  const handleGoParent = () => {
    if (!activeMedium || !listing || listing.breadcrumbs.length <= 1) return;
    const parent = listing.breadcrumbs[listing.breadcrumbs.length - 2];
    void loadDirectory(activeMedium, {
      path: parent.path,
      folderId: parent.id,
    });
  };

  const {
    handleMkdir,
    handleSingleRename,
    handleDelete,
    executeTransfer,
    handleTransferSelectedTo,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    handleCopyPath,
  } = useFilePaneActions({
    activeMedium,
    listing,
    selectedItems,
    mkdirName,
    setMkdirName,
    setMkdirBusy,
    setShowMkdir,
    renameTarget,
    renameDraft,
    setRenameTarget,
    setRenameBusy,
    setBusyAction,
    refreshCurrent,
    onAnyPaneShouldReload,
    onMediaChanged,
    notify,
  });

  // Keyboard shortcuts
  useEffect(() => {
    if (!isActivePane || anyModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const tag = target?.tagName;
      if (
        tag === 'TEXTAREA' ||
        tag === 'SELECT' ||
        (tag === 'INPUT' && (target as HTMLInputElement).type !== 'checkbox')
      ) {
        return;
      }

      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'a') {
        e.preventDefault();
        setSelectedIds(new Set(displayedEntries.map((x) => x.id)));
        anchorIdxRef.current = displayedEntries.length > 0 ? 0 : null;
      } else if (e.key === 'F2' && !readOnly && selectedItems.length === 1) {
        e.preventDefault();
        setRenameTarget(selectedItems[0]);
        setRenameDraft(selectedItems[0].name);
      } else if (e.key === 'Delete' && !readOnly && selectedItems.length > 0 && !busyAction) {
        e.preventDefault();
        void handleDelete(selectedItems);
      } else if (e.key === 'Escape') {
        if (ctxMenu) closeContextMenu(true);
        else if (selectedIds.size > 0) {
          setSelectedIds(new Set());
          anchorIdxRef.current = null;
        }
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [
    isActivePane,
    anyModalOpen,
    displayedEntries,
    readOnly,
    selectedItems,
    selectedIds.size,
    busyAction,
    ctxMenu,
    closeContextMenu,
    handleDelete,
  ]);

  // Context menu openers
  const openRowContextMenu = useCallback(
    (e: React.MouseEvent, idx: number, entry: FmEntry) => {
      e.preventDefault();
      e.stopPropagation();
      onActivatePane();
      if (!selectedIdsRef.current.has(entry.id)) {
        setSelectedIds(new Set([entry.id]));
        anchorIdxRef.current = idx;
      }
      ctxMenuTriggerRef.current = e.currentTarget instanceof HTMLElement ? e.currentTarget : null;
      const estW = 216;
      const estH = 340;
      const x = Math.min(e.clientX, Math.max(8, window.innerWidth - estW - 8));
      const y = Math.min(e.clientY, Math.max(8, window.innerHeight - estH - 8));
      setCtxMenu({ x, y, kind: 'item', targetEntry: entry });
    },
    [onActivatePane]
  );

  const openBlankContextMenu = useCallback(
    (e: React.MouseEvent) => {
      e.preventDefault();
      onActivatePane();
      ctxMenuTriggerRef.current = e.currentTarget instanceof HTMLElement ? e.currentTarget : null;
      const estW = 200;
      const estH = 210;
      const x = Math.min(e.clientX, Math.max(8, window.innerWidth - estW - 8));
      const y = Math.min(e.clientY, Math.max(8, window.innerHeight - estH - 8));
      setCtxMenu({ x, y, kind: 'blank' });
    },
    [onActivatePane]
  );

  const openRowContextMenuFromElement = useCallback(
    (anchorEl: HTMLElement, idx: number, entry: FmEntry) => {
      onActivatePane();
      if (!selectedIdsRef.current.has(entry.id)) {
        setSelectedIds(new Set([entry.id]));
        anchorIdxRef.current = idx;
      }
      ctxMenuTriggerRef.current = anchorEl;
      const rect = anchorEl.getBoundingClientRect();
      const estW = 216;
      const estH = 340;
      const x = Math.max(8, Math.min(rect.right - estW, window.innerWidth - estW - 8));
      const y = Math.max(8, Math.min(rect.bottom + 4, window.innerHeight - estH - 8));
      setCtxMenu({ x, y, kind: 'item', targetEntry: entry });
    },
    [onActivatePane]
  );

  const openBlankContextMenuFromElement = useCallback(
    (anchorEl: HTMLElement) => {
      onActivatePane();
      ctxMenuTriggerRef.current = anchorEl;
      const rect = anchorEl.getBoundingClientRect();
      const estW = 200;
      const estH = 210;
      const x = Math.max(8, Math.min(rect.left + 16, window.innerWidth - estW - 8));
      const y = Math.max(8, Math.min(rect.top + 16, window.innerHeight - estH - 8));
      setCtxMenu({ x, y, kind: 'blank' });
    },
    [onActivatePane]
  );

  const dnd = useDragDropController({
    paneId,
    onActivatePane,
    notify,
    activeMedium,
    listing,
    readOnly,
    busyAction,
    selectedIds,
    setSelectedIds,
    anchorIdxRef,
    selectedItems,
    dragPayload,
    onDragPayloadChange,
    executeTransfer,
  });

  const localMedia = media.filter((m) => m.group === 'local');
  const mountMedia = media.filter((m) => m.group === 'mount');
  const gdriveMedia = media.filter((m) => m.group === 'gdrive');

  const canTransferToPeer = Boolean(
    peerLocation &&
      !peerLocation.readOnly &&
      selectedItems.length > 0 &&
      !(
        peerLocation.medium === activeMedium?.medium &&
        peerLocation.driveId === activeMedium?.drive_id &&
        peerLocation.path === listing?.current_path
      )
  );

  // Determine default output dir for SyncCloudModal if peer pane is local
  const suggestedLocalOutputDir =
    peerLocation && peerLocation.medium === 'local' ? peerLocation.path : undefined;

  return {
    paneId,
    paneLabel,
    isActivePane,
    onActivatePane,
    media,
    tasks,
    compact,
    peerLocation,
    dragPayload,
    onAnyPaneShouldReload,
    onMediaChanged,
    onOpenAddRoot,
    notify,
    selectedMediumId,
    setSelectedMediumId,
    activeMedium,
    isMissingRoot,
    initializingRoot,
    handleInitMissingRoot,
    listing,
    loading,
    error,
    liveMode,
    setLiveMode,
    selectedIds,
    setSelectedIds,
    anchorIdxRef,
    searchMode,
    setSearchMode,
    searchInput,
    deferredSearchInput,
    setSearchInput,
    kindFilter,
    setKindFilter,
    globalResults,
    setGlobalResults,
    searchingGlobal,
    sortKey,
    sortAsc,
    editingPath,
    setEditingPath,
    pathDraft,
    setPathDraft,
    ctxMenu,
    setCtxMenu,
    closeContextMenu,
    ctxMenuRef,
    showMkdir,
    setShowMkdir,
    mkdirName,
    setMkdirName,
    mkdirBusy,
    renameTarget,
    setRenameTarget,
    renameDraft,
    setRenameDraft,
    renameBusy,
    previewTarget,
    setPreviewTarget,
    showBatchRename,
    setShowBatchRename,
    transferAction,
    setTransferAction,
    showSyncModal,
    setShowSyncModal,
    showCompareStrm,
    setShowCompareStrm,
    showLocalOrganize,
    setShowLocalOrganize,
    busyAction,
    loadDirectory,
    refreshCurrent,
    handleGlobalSearch,
    displayedEntries,
    entryCounts,
    selectedItems,
    readOnly,
    isGdrive,
    toggleSort,
    toggleSelectAll,
    handleRowSelect,
    handleStartRename,
    handleOpenEntry,
    handleGoParent,
    handleMkdir,
    handleSingleRename,
    handleDelete,
    handleTransferSelectedTo,
    handleNotifyRefresh,
    handleRemoveCustomRoot,
    handleCopyPath,
    openRowContextMenu,
    openBlankContextMenu,
    openRowContextMenuFromElement,
    openBlankContextMenuFromElement,
    localMedia,
    mountMedia,
    gdriveMedia,
    canTransferToPeer,
    suggestedLocalOutputDir,
    ...dnd,
  };
}

export type FilePaneController = ReturnType<typeof useFilePaneState>;
