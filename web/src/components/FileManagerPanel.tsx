import React, { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import {
  ArrowDown,
  ArrowLeftRight,
  ArrowUp,
  ArrowUpDown,
  CheckSquare,
  ChevronRight,
  ClipboardCopy,
  Cloud,
  Columns2,
  Copy,
  CornerLeftUp,
  Edit3,
  Eye,
  File,
  FileCode2,
  FileText,
  Film,
  Folder,
  FolderOpen,
  FolderPlus,
  FolderSync,
  GitCompare,
  HardDrive,
  Image as ImageIcon,
  Loader2,
  Lock,
  MoveRight,
  PanelTop,
  Radio,
  RefreshCw,
  Search,
  Subtitles,
  Trash2,
  Wand2,
  Wrench,
  X,
} from 'lucide-react';
import type {
  DriveRecord,
  FmEntry,
  FmListResp,
  FmStorageMedium,
  SyncTask,
} from '../types';
import { api } from '../api';
import {
  Modal,
  btnDangerCls,
  btnGhostCls,
  btnPrimaryCls,
  btnSecondaryCls,
  inputCls,
  selectInlineCls,
} from './UiPrimitives';
import {
  AddCustomRootModal,
  BatchRenameModal,
  CompareStrmModal,
  LocalOrganizeModal,
  PreviewEditModal,
  SyncCloudModal,
  TargetDirPickerModal,
  formatBytes,
} from './FileManagerModals';

interface PaneLocation {
  mediumId: string;
  medium: 'local' | 'gdrive';
  driveId: string;
  path: string;
  folderId: string;
  readOnly: boolean;
}

interface FmDragPayload {
  srcPaneId: string;
  srcMedium: 'local' | 'gdrive';
  srcDriveId: string;
  srcPath: string;
  srcReadOnly: boolean;
  items: { id: string; name: string; path: string; is_dir: boolean }[];
}

interface ContextMenuState {
  x: number;
  y: number;
  kind: 'item' | 'blank';
  targetEntry?: FmEntry;
}

type SortKey = 'name' | 'size' | 'modified_time';

function formatUnixTime(ts: number): string {
  if (!ts || ts <= 0) return '-';
  const d = new Date(ts * 1000);
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

function EntryIcon({ kind, isDir }: { kind: string; isDir: boolean }) {
  if (isDir || kind === 'dir') {
    return <Folder className="h-4 w-4 text-amber-500 shrink-0" />;
  }
  switch (kind) {
    case 'video':
      return <Film className="h-4 w-4 text-indigo-500 shrink-0" />;
    case 'strm':
      return <FileCode2 className="h-4 w-4 text-emerald-500 shrink-0" />;
    case 'subtitle':
      return <Subtitles className="h-4 w-4 text-cyan-500 shrink-0" />;
    case 'image':
      return <ImageIcon className="h-4 w-4 text-pink-500 shrink-0" />;
    case 'text':
      return <FileText className="h-4 w-4 text-slate-500 dark:text-zinc-400 shrink-0" />;
    default:
      return <File className="h-4 w-4 text-slate-400 dark:text-zinc-500 shrink-0" />;
  }
}

function resolveDropAction(
  drag: FmDragPayload,
  dstMedium: 'local' | 'gdrive',
  dstDriveId: string,
  ev: { ctrlKey: boolean; altKey: boolean; metaKey: boolean; shiftKey: boolean }
): { action: 'copy' | 'move'; sameStore: boolean } {
  const sameStore = drag.srcMedium === dstMedium && drag.srcDriveId === dstDriveId;
  if (drag.srcReadOnly) {
    return { action: 'copy', sameStore };
  }
  if (sameStore) {
    const copyMod = ev.ctrlKey || ev.altKey || ev.metaKey;
    return { action: copyMod ? 'copy' : 'move', sameStore };
  }
  // Cross-medium or cross-drive defaults to safe copy; Shift switches to move
  return { action: ev.shiftKey ? 'move' : 'copy', sameStore };
}

interface FilePaneProps {
  paneId: string;
  paneLabel?: string;
  isActivePane: boolean;
  onActivatePane: () => void;
  media: FmStorageMedium[];
  tasks: SyncTask[];
  initialMediumId: string;
  compact: boolean;
  peerLocation: PaneLocation | null;
  dragPayload: FmDragPayload | null;
  onDragPayloadChange: (p: FmDragPayload | null) => void;
  reloadSignal: number;
  onLocationChange: (loc: PaneLocation | null) => void;
  onAnyPaneShouldReload: () => void;
  onMediaChanged: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}

function FilePane({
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
  notify,
}: FilePaneProps) {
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
  const [liveMode, setLiveMode] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const anchorIdxRef = useRef<number | null>(null);

  const [searchMode, setSearchMode] = useState<'local' | 'global'>('local');
  const [searchInput, setSearchInput] = useState('');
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
  const [dropHighlight, setDropHighlight] = useState<{
    targetKey: string;
    label: string;
    action: 'copy' | 'move';
    sameStore: boolean;
    forbidden?: boolean;
  } | null>(null);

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
  useEffect(() => {
    if (!dragPayload) {
      setDropHighlight(null);
    }
  }, [dragPayload]);

  // Dismiss context menu on outside click / scroll / escape
  useEffect(() => {
    if (!ctxMenu) return;
    const onDown = (e: MouseEvent) => {
      if (ctxMenuRef.current && ctxMenuRef.current.contains(e.target as Node)) return;
      setCtxMenu(null);
    };
    const onScroll = () => setCtxMenu(null);
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setCtxMenu(null);
    };
    window.addEventListener('mousedown', onDown, true);
    window.addEventListener('scroll', onScroll, true);
    window.addEventListener('keydown', onKey);
    return () => {
      window.removeEventListener('mousedown', onDown, true);
      window.removeEventListener('scroll', onScroll, true);
      window.removeEventListener('keydown', onKey);
    };
  }, [ctxMenu]);

  const loadDirectory = useCallback(
    async (
      m: FmStorageMedium,
      opts?: { path?: string; folderId?: string; live?: boolean }
    ) => {
      setLoading(true);
      setError('');
      setGlobalResults(null);
      setSelectedIds(new Set());
      anchorIdxRef.current = null;
      try {
        const useLive = m.medium === 'gdrive' ? Boolean(opts?.live ?? liveMode) : false;
        const resp = await api.fmList({
          medium: m.medium,
          drive_id: m.drive_id,
          path: m.medium === 'local' ? opts?.path ?? m.root_path : '',
          folder_id: m.medium === 'gdrive' ? opts?.folderId ?? '' : '',
          live: useLive,
        });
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
      } catch (e: any) {
        setError(e.message || '加载目录失败');
      } finally {
        setLoading(false);
      }
    },
    [liveMode, onLocationChange]
  );

  // Reload when active medium switches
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
  }, [activeMedium?.id]);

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
      await loadDirectory(activeMedium, {
        path: listing?.current_path || activeMedium.root_path,
        folderId: listing?.current_id || '',
        live: forceLive || liveMode,
      });
      if (forceLive) {
        notify('info', '已通过 Google Drive API 实时同步当前目录');
      }
    },
    [activeMedium, listing, liveMode, loadDirectory, notify]
  );

  const handleGlobalSearch = async (e?: React.FormEvent) => {
    if (e) e.preventDefault();
    if (!activeMedium) return;
    const q = searchInput.trim();
    if (!q) {
      setGlobalResults(null);
      return;
    }
    setSearchingGlobal(true);
    setSelectedIds(new Set());
    anchorIdxRef.current = null;
    try {
      const res = await api.fmSearch({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        root_path: listing?.current_path || activeMedium.root_path,
        q,
        kind: kindFilter,
        limit: 200,
      });
      setGlobalResults({
        query: res.query,
        truncated: res.truncated,
        entries: res.entries,
      });
    } catch (err: any) {
      notify('error', err.message || '全局搜索失败');
    } finally {
      setSearchingGlobal(false);
    }
  };

  const displayedEntries = useMemo(() => {
    const raw = globalResults ? globalResults.entries : listing?.entries || [];
    const q = !globalResults && searchMode === 'local' ? searchInput.trim().toLowerCase() : '';
    const filtered = raw.filter((it) => {
      if (kindFilter !== 'all' && it.media_kind !== kindFilter) return false;
      if (q && !it.name.toLowerCase().includes(q) && !it.path.toLowerCase().includes(q)) {
        return false;
      }
      return true;
    });
    return [...filtered].sort((a, b) => {
      if (a.is_dir !== b.is_dir) return a.is_dir ? -1 : 1;
      let cmp = 0;
      if (sortKey === 'name') {
        cmp = a.name.localeCompare(b.name, 'zh-Hans-CN', { numeric: true, sensitivity: 'base' });
      } else if (sortKey === 'size') {
        cmp = a.size - b.size;
      } else {
        cmp = a.modified_time - b.modified_time;
      }
      return sortAsc ? cmp : -cmp;
    });
  }, [globalResults, listing, searchMode, searchInput, kindFilter, sortKey, sortAsc]);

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
  const handleRowSelect = (
    idx: number,
    entry: FmEntry,
    ev: { ctrlKey: boolean; metaKey: boolean; shiftKey: boolean },
    fromCheckbox = false
  ) => {
    onActivatePane();
    const isCtrl = ev.ctrlKey || ev.metaKey;
    const isShift = ev.shiftKey;

    if (isShift && anchorIdxRef.current !== null && displayedEntries.length > 0) {
      const start = Math.min(anchorIdxRef.current, idx);
      const end = Math.max(anchorIdxRef.current, idx);
      const rangeIds = displayedEntries.slice(start, end + 1).map((e) => e.id);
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
  };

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

  const handleMkdir = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeMedium || !listing || !mkdirName.trim()) return;
    setMkdirBusy(true);
    try {
      await api.fmMkdir({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        parent_path: listing.current_path,
        parent_id: listing.current_id,
        name: mkdirName.trim(),
      });
      notify('success', `已新建文件夹「${mkdirName.trim()}」`);
      setMkdirName('');
      setShowMkdir(false);
      await refreshCurrent(false);
    } catch (err: any) {
      notify('error', err.message || '新建文件夹失败');
    } finally {
      setMkdirBusy(false);
    }
  };

  const handleSingleRename = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!activeMedium || !renameTarget || !renameDraft.trim()) return;
    setRenameBusy(true);
    try {
      await api.fmRename({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        item_id: renameTarget.id,
        new_name: renameDraft.trim(),
      });
      notify('success', `已重命名为「${renameDraft.trim()}」`);
      setRenameTarget(null);
      await refreshCurrent(false);
    } catch (err: any) {
      notify('error', err.message || '重命名失败');
    } finally {
      setRenameBusy(false);
    }
  };

  const handleDelete = useCallback(
    async (itemsToDelete: FmEntry[]) => {
      if (!activeMedium || itemsToDelete.length === 0) return;
      const gd = activeMedium.medium === 'gdrive';
      const actionText = gd ? '移入 Google Drive 回收站' : '永久删除';
      const names = itemsToDelete
        .slice(0, 3)
        .map((i) => i.name)
        .join('、');
      const extra = itemsToDelete.length > 3 ? ` 等共 ${itemsToDelete.length} 项` : '';
      if (!window.confirm(`确定要将「${names}${extra}」${actionText}吗？`)) return;

      setBusyAction(true);
      try {
        const res = await api.fmDelete({
          medium: activeMedium.medium,
          drive_id: activeMedium.drive_id,
          item_ids: itemsToDelete.map((i) => i.id),
        });
        if (res.failed > 0) {
          notify('error', `删除完成：成功 ${res.succeeded}，失败 ${res.failed}（${res.errors[0] || ''}）`);
        } else {
          notify('success', `已${gd ? '移入回收站' : '删除'} ${res.succeeded} 个项目`);
        }
        await refreshCurrent(false);
      } catch (err: any) {
        notify('error', err.message || '删除失败');
      } finally {
        setBusyAction(false);
      }
    },
    [activeMedium, notify, refreshCurrent]
  );

  const executeTransfer = useCallback(
    async (
      action: 'copy' | 'move',
      src: { medium: string; drive_id: string; item_ids: string[] },
      target: { medium: string; drive_id: string; path: string; folder_id: string }
    ) => {
      if (src.item_ids.length === 0) return;
      setBusyAction(true);
      try {
        const payload = {
          src_medium: src.medium,
          src_drive_id: src.drive_id,
          item_ids: src.item_ids,
          dst_medium: target.medium,
          dst_drive_id: target.drive_id,
          dst_path: target.path,
          dst_folder_id: target.folder_id,
        };
        const res = action === 'move' ? await api.fmMove(payload) : await api.fmCopy(payload);
        if (res.failed > 0) {
          notify(
            'error',
            `${action === 'move' ? '移动' : '复制'}完成：成功 ${res.succeeded}，失败 ${res.failed}（${res.errors[0] || ''}）`
          );
        } else {
          notify('success', `已${action === 'move' ? '移动' : '复制'} ${res.succeeded} 个项目`);
        }
        onAnyPaneShouldReload();
      } catch (err: any) {
        notify('error', err.message || `${action === 'move' ? '移动' : '复制'}失败`);
      } finally {
        setBusyAction(false);
      }
    },
    [notify, onAnyPaneShouldReload]
  );

  const handleTransferSelectedTo = async (
    action: 'copy' | 'move',
    target: { medium: string; drive_id: string; path: string; folder_id: string }
  ) => {
    if (!activeMedium || selectedItems.length === 0) return;
    await executeTransfer(
      action,
      {
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        item_ids: selectedItems.map((i) => i.id),
      },
      target
    );
  };

  const handleNotifyRefresh = async (
    refreshRclone: boolean,
    refreshEmby: boolean,
    overridePaths?: string[]
  ) => {
    if (!activeMedium || !listing) return;
    const paths =
      overridePaths && overridePaths.length > 0
        ? overridePaths
        : selectedItems.length > 0
          ? selectedItems.map((i) => i.path)
          : [listing.current_path];
    setBusyAction(true);
    try {
      const res = await api.fmNotifyRefresh({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        paths,
        refresh_rclone: refreshRclone,
        refresh_emby: refreshEmby,
      });
      notify('success', res.messages[0] || '刷新通知已发送');
    } catch (err: any) {
      notify('error', err.message || '触发刷新失败');
    } finally {
      setBusyAction(false);
    }
  };

  const handleRemoveCustomRoot = async () => {
    if (!activeMedium || !activeMedium.removable) return;
    if (!window.confirm(`确定从快捷目录移除「${activeMedium.label}」吗？（不会删除磁盘文件）`)) return;
    try {
      await api.fmDeleteRoot(activeMedium.id);
      notify('info', `已移除快捷目录「${activeMedium.label}」`);
      await onMediaChanged();
    } catch (err: any) {
      notify('error', err.message || '移除失败');
    }
  };

  const handleCopyPath = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      notify('info', `已复制路径：${text}`);
    } catch {
      notify('info', text);
    }
  };

  // Keyboard shortcuts for active pane (Ctrl+A / F2 / Delete / Escape)
  useEffect(() => {
    if (!isActivePane || anyModalOpen) return;
    const onKeyDown = (e: KeyboardEvent) => {
      const tag = (e.target as HTMLElement | null)?.tagName;
      if (tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT') return;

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
        if (ctxMenu) setCtxMenu(null);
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
    handleDelete,
  ]);

  // Context menu openers
  const openRowContextMenu = (e: React.MouseEvent, idx: number, entry: FmEntry) => {
    e.preventDefault();
    e.stopPropagation();
    onActivatePane();
    if (!selectedIds.has(entry.id)) {
      setSelectedIds(new Set([entry.id]));
      anchorIdxRef.current = idx;
    }
    const estW = 216;
    const estH = 340;
    const x = Math.min(e.clientX, Math.max(8, window.innerWidth - estW - 8));
    const y = Math.min(e.clientY, Math.max(8, window.innerHeight - estH - 8));
    setCtxMenu({ x, y, kind: 'item', targetEntry: entry });
  };

  const openBlankContextMenu = (e: React.MouseEvent) => {
    e.preventDefault();
    onActivatePane();
    const estW = 200;
    const estH = 210;
    const x = Math.min(e.clientX, Math.max(8, window.innerWidth - estW - 8));
    const y = Math.min(e.clientY, Math.max(8, window.innerHeight - estH - 8));
    setCtxMenu({ x, y, kind: 'blank' });
  };

  // Drag-and-drop handlers
  const handleRowDragStart = (e: React.DragEvent, idx: number, entry: FmEntry) => {
    if (!activeMedium || !listing || busyAction) {
      e.preventDefault();
      return;
    }
    onActivatePane();
    let dragItems: FmEntry[];
    if (selectedIds.has(entry.id)) {
      dragItems = selectedItems;
    } else {
      setSelectedIds(new Set([entry.id]));
      anchorIdxRef.current = idx;
      dragItems = [entry];
    }
    const payload: FmDragPayload = {
      srcPaneId: paneId,
      srcMedium: activeMedium.medium,
      srcDriveId: activeMedium.drive_id,
      srcPath: listing.current_path,
      srcReadOnly: readOnly,
      items: dragItems.map((it) => ({
        id: it.id,
        name: it.name,
        path: it.path,
        is_dir: it.is_dir,
      })),
    };
    onDragPayloadChange(payload);
    e.dataTransfer.effectAllowed = readOnly ? 'copy' : 'copyMove';
    e.dataTransfer.setData('text/plain', dragItems.map((i) => i.name).join(', '));
  };

  const handleRowDragEnd = () => {
    onDragPayloadChange(null);
    setDropHighlight(null);
  };

  const canDropOntoTarget = (
    targetPath: string,
    targetFolderId: string
  ): { allowed: boolean; reason?: string } => {
    if (!dragPayload || !activeMedium) return { allowed: false };
    if (readOnly) return { allowed: false, reason: '目标网盘为只读，无法投放' };
    const sameStore =
      dragPayload.srcMedium === activeMedium.medium &&
      dragPayload.srcDriveId === activeMedium.drive_id;
    if (sameStore) {
      if (targetPath === dragPayload.srcPath) {
        return { allowed: false };
      }
      // Cannot drop a folder into itself or inside one of the dragged folders
      for (const it of dragPayload.items) {
        if (it.id === targetFolderId || it.path === targetPath) {
          return { allowed: false };
        }
        if (it.is_dir && targetPath.startsWith(`${it.path.replace(/\/$/, '')}/`)) {
          return { allowed: false };
        }
      }
    }
    return { allowed: true };
  };

  const handleDragOverTarget = (
    e: React.DragEvent,
    targetKey: string,
    targetPath: string,
    targetFolderId: string
  ) => {
    if (!dragPayload || !activeMedium) return;
    const check = canDropOntoTarget(targetPath, targetFolderId);
    if (!check.allowed) {
      if (check.reason) {
        e.preventDefault();
        e.dataTransfer.dropEffect = 'none';
        setDropHighlight({
          targetKey,
          label: check.reason,
          action: 'copy',
          sameStore: false,
          forbidden: true,
        });
      }
      return;
    }
    e.preventDefault();
    e.stopPropagation();
    const { action, sameStore } = resolveDropAction(
      dragPayload,
      activeMedium.medium,
      activeMedium.drive_id,
      e
    );
    e.dataTransfer.dropEffect = action;
    const hint = sameStore
      ? action === 'move'
        ? '按住 Ctrl 改为复制'
        : '松手将复制'
      : action === 'copy'
        ? '按住 Shift 改为移动'
        : '松手将移动';
    setDropHighlight({
      targetKey,
      label: `${action === 'move' ? '移动' : '复制'} ${dragPayload.items.length} 项到 ${targetPath}（${hint}）`,
      action,
      sameStore,
    });
  };

  const handleDropOnTarget = (
    e: React.DragEvent,
    targetPath: string,
    targetFolderId: string
  ) => {
    e.preventDefault();
    e.stopPropagation();
    const currentDrag = dragPayload;
    onDragPayloadChange(null);
    setDropHighlight(null);
    if (!currentDrag || !activeMedium) return;
    const check = canDropOntoTarget(targetPath, targetFolderId);
    if (!check.allowed) {
      if (check.reason) notify('error', check.reason);
      return;
    }
    const { action } = resolveDropAction(
      currentDrag,
      activeMedium.medium,
      activeMedium.drive_id,
      e
    );
    void executeTransfer(
      action,
      {
        medium: currentDrag.srcMedium,
        drive_id: currentDrag.srcDriveId,
        item_ids: currentDrag.items.map((i) => i.id),
      },
      {
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        path: targetPath,
        folder_id: targetFolderId,
      }
    );
  };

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

  return (
    <div
      onMouseDown={onActivatePane}
      className={`relative flex flex-col rounded-lg border bg-white dark:bg-zinc-900 shadow-sm overflow-hidden min-w-0 transition-colors ${
        dropHighlight?.targetKey === '__pane__'
          ? dropHighlight.forbidden
            ? 'border-amber-400 ring-2 ring-amber-400/40'
            : 'border-blue-500 ring-2 ring-blue-500/30'
          : isActivePane && paneLabel
            ? 'border-blue-400/70 dark:border-blue-600/60'
            : 'border-slate-200/90 dark:border-zinc-800'
      }`}
    >
      {/* Pane Header: Medium Switcher + Source Badge */}
      <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2.5 border-b border-slate-200/80 dark:border-zinc-800 bg-slate-50/70 dark:bg-zinc-900/80">
        <div className="flex items-center gap-2 min-w-0 flex-1">
          {paneLabel && (
            <span
              className={`rounded px-1.5 py-0.5 text-[11px] font-semibold shrink-0 ${
                isActivePane
                  ? 'bg-blue-600 text-white'
                  : 'bg-slate-200/80 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300'
              }`}
            >
              {paneLabel}
            </span>
          )}
          <div className="flex items-center gap-1.5 min-w-0 flex-1 max-w-md">
            {isGdrive ? (
              <Cloud className="h-4 w-4 text-blue-500 shrink-0" />
            ) : (
              <HardDrive className="h-4 w-4 text-emerald-600 dark:text-emerald-400 shrink-0" />
            )}
            <select
              value={activeMedium?.id || ''}
              onChange={(e) => setSelectedMediumId(e.target.value)}
              className={`${selectInlineCls} h-8 text-xs flex-1 min-w-0`}
            >
              {localMedia.length > 0 && (
                <optgroup label="本地目录">
                  {localMedia.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label} ({m.subtitle})
                    </option>
                  ))}
                </optgroup>
              )}
              {mountMedia.length > 0 && (
                <optgroup label="挂载目录">
                  {mountMedia.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label} ({m.subtitle})
                    </option>
                  ))}
                </optgroup>
              )}
              {gdriveMedia.length > 0 && (
                <optgroup label="Google Drive 网盘">
                  {gdriveMedia.map((m) => (
                    <option key={m.id} value={m.id}>
                      {m.label} ({m.subtitle}){m.read_only ? ' [只读]' : ''}
                    </option>
                  ))}
                </optgroup>
              )}
            </select>
            {activeMedium?.removable && (
              <button
                type="button"
                title="移除该自定义快捷目录"
                onClick={() => void handleRemoveCustomRoot()}
                className="h-8 w-8 inline-flex items-center justify-center rounded-md border border-slate-200 dark:border-zinc-700 text-slate-400 hover:text-red-500 hover:border-red-200 dark:hover:border-red-800 transition-colors shrink-0"
              >
                <X className="h-3.5 w-3.5" />
              </button>
            )}
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-1.5 shrink-0">
          {readOnly && (
            <span className="inline-flex items-center gap-1 rounded-full bg-amber-50 dark:bg-amber-950/50 border border-amber-200/80 dark:border-amber-800/60 px-2 py-0.5 text-[11px] font-medium text-amber-700 dark:text-amber-300">
              <Lock className="h-3 w-3" /> 只读
            </span>
          )}
          {isGdrive && listing && (
            <>
              <span
                className={`inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[11px] font-medium border ${
                  listing.source === 'live_api'
                    ? 'bg-blue-50 dark:bg-blue-950/50 border-blue-200 dark:border-blue-800/70 text-blue-700 dark:text-blue-300'
                    : 'bg-slate-100 dark:bg-zinc-800 border-slate-200 dark:border-zinc-700 text-slate-600 dark:text-zinc-300'
                }`}
              >
                {listing.source === 'live_api' ? '实时 API' : '目录树'}
              </span>
              <button
                type="button"
                disabled={loading}
                onClick={() => void refreshCurrent(true)}
                title="调用 Google Drive API 实时拉取当前目录并同步本地目录树"
                className={`${btnGhostCls} h-7 text-[11px]`}
              >
                <Radio className="h-3 w-3 text-blue-500" />
                实时刷新
              </button>
              <label
                className="inline-flex items-center gap-1 text-[11px] text-slate-600 dark:text-zinc-400 cursor-pointer select-none pl-1"
                title="开启后每次进入云端目录均实时查询 Google API"
              >
                <input
                  type="checkbox"
                  checked={liveMode}
                  onChange={(e) => setLiveMode(e.target.checked)}
                  className="rounded border-slate-300 text-blue-600 h-3.5 w-3.5"
                />
                实时模式
              </label>
            </>
          )}
        </div>
      </div>

      {/* Cloud Drive Carrier & Stream Status Strip */}
      {isGdrive && activeMedium && (
        <div className="flex flex-wrap items-center gap-x-2.5 gap-y-1 px-3.5 py-1.5 border-b border-slate-100 dark:border-zinc-800/80 bg-indigo-50/40 dark:bg-indigo-950/20 text-[11px]">
          <span
            title={listing?.account_email || activeMedium.account_email || ''}
            className="inline-flex items-center gap-1 text-slate-700 dark:text-zinc-200 font-medium"
          >
            <span
              className={`h-1.5 w-1.5 rounded-full ${
                readOnly ? 'bg-amber-500' : 'bg-emerald-500'
              }`}
            />
            主账号：{listing?.account_name || activeMedium.account_name || '未绑定'}
          </span>
          <span className="text-slate-300 dark:text-zinc-700">|</span>
          <span className="inline-flex items-center gap-1 rounded bg-indigo-100/80 dark:bg-indigo-950/70 border border-indigo-200/80 dark:border-indigo-800/60 px-1.5 py-0.5 text-indigo-700 dark:text-indigo-300">
            {listing?.read_stream_summary || activeMedium.read_stream_summary || '读流：单账号'}
          </span>
          <span
            className={`inline-flex items-center gap-1 rounded border px-1.5 py-0.5 ${
              readOnly
                ? 'bg-amber-50 dark:bg-amber-950/40 border-amber-200/80 dark:border-amber-800/60 text-amber-700 dark:text-amber-300'
                : 'bg-emerald-50 dark:bg-emerald-950/40 border-emerald-200/80 dark:border-emerald-800/60 text-emerald-700 dark:text-emerald-300'
            }`}
          >
            {listing?.write_stream_summary || activeMedium.write_stream_summary || (readOnly ? '只读锁定' : '可写')}
          </span>
        </div>
      )}

      {/* Breadcrumbs (also Drag-and-Drop targets!) + Local Direct Path Input */}
      <div className="flex items-center justify-between gap-2 px-3.5 py-2 border-b border-slate-100 dark:border-zinc-800/80 bg-white dark:bg-zinc-900">
        <div className="flex items-center gap-1.5 min-w-0 flex-1">
          <button
            type="button"
            disabled={!listing || listing.breadcrumbs.length <= 1 || loading}
            onClick={handleGoParent}
            title="返回上一级"
            className="h-7 w-7 inline-flex items-center justify-center rounded border border-slate-200 dark:border-zinc-700/80 text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800 disabled:opacity-40 shrink-0"
          >
            <CornerLeftUp className="h-3.5 w-3.5" />
          </button>

          {editingPath && !isGdrive ? (
            <form
              onSubmit={(e) => {
                e.preventDefault();
                setEditingPath(false);
                if (activeMedium && pathDraft.trim()) {
                  void loadDirectory(activeMedium, { path: pathDraft.trim() });
                }
              }}
              className="flex items-center gap-1.5 flex-1 min-w-0"
            >
              <input
                value={pathDraft}
                onChange={(e) => setPathDraft(e.target.value)}
                autoFocus
                onBlur={() => setEditingPath(false)}
                className="flex-1 h-7 rounded border border-blue-400 bg-white dark:bg-zinc-950 px-2 text-xs font-mono text-slate-800 dark:text-zinc-100 focus:outline-none"
              />
            </form>
          ) : (
            <div className="flex items-center flex-wrap gap-0.5 text-xs min-w-0 overflow-hidden">
              {(listing?.breadcrumbs || []).map((b, idx, arr) => {
                const bcKey = `bc:${b.id}:${b.path}`;
                const isDropOver = dropHighlight?.targetKey === bcKey;
                return (
                  <React.Fragment key={`${b.id}-${idx}`}>
                    {idx > 0 && <ChevronRight className="h-3 w-3 text-slate-400 shrink-0" />}
                    <button
                      type="button"
                      onClick={() =>
                        activeMedium &&
                        void loadDirectory(activeMedium, { path: b.path, folderId: b.id })
                      }
                      onDragOver={(e) => handleDragOverTarget(e, bcKey, b.path, b.id)}
                      onDragLeave={() =>
                        setDropHighlight((cur) => (cur?.targetKey === bcKey ? null : cur))
                      }
                      onDrop={(e) => handleDropOnTarget(e, b.path, b.id)}
                      className={`rounded px-1.5 py-0.5 truncate max-w-[180px] transition-all ${
                        isDropOver
                          ? 'ring-2 ring-blue-500 bg-blue-50 dark:bg-blue-950/60 text-blue-700 dark:text-blue-300 font-semibold'
                          : idx === arr.length - 1
                            ? 'font-semibold text-slate-800 dark:text-zinc-100 bg-slate-100 dark:bg-zinc-800'
                            : 'text-slate-500 dark:text-zinc-400 hover:text-blue-600 dark:hover:text-blue-400 hover:bg-slate-50 dark:hover:bg-zinc-800/60'
                      }`}
                      title={b.path}
                    >
                      {b.name}
                    </button>
                  </React.Fragment>
                );
              })}
            </div>
          )}
        </div>

        <div className="flex items-center gap-1 shrink-0">
          {!isGdrive && (
            <button
              type="button"
              onClick={() => {
                setPathDraft(listing?.current_path || '');
                setEditingPath((v) => !v);
              }}
              title="手动输入路径跳转"
              className="h-7 px-2 rounded text-[11px] text-slate-500 hover:text-blue-600 hover:bg-slate-50 dark:hover:bg-zinc-800"
            >
              跳转路径
            </button>
          )}
          <button
            type="button"
            disabled={loading}
            onClick={() => void refreshCurrent(false)}
            title="刷新当前列表"
            className="h-7 w-7 inline-flex items-center justify-center rounded border border-slate-200 dark:border-zinc-700/80 text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800"
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loading ? 'animate-spin text-blue-500' : ''}`} />
          </button>
        </div>
      </div>

      {/* Search + Utility Action Row */}
      <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 border-b border-slate-100 dark:border-zinc-800/80 bg-slate-50/40 dark:bg-zinc-950/30">
        <form onSubmit={(e) => void handleGlobalSearch(e)} className="flex items-center gap-1.5 flex-1 min-w-[220px]">
          <div className="inline-flex rounded-md border border-slate-200 dark:border-zinc-700 overflow-hidden shrink-0">
            <button
              type="button"
              onClick={() => {
                setSearchMode('local');
                setGlobalResults(null);
              }}
              className={`px-2 h-7 text-[11px] font-medium transition-colors ${
                searchMode === 'local'
                  ? 'bg-blue-600 text-white'
                  : 'bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-400'
              }`}
            >
              当前筛选
            </button>
            <button
              type="button"
              onClick={() => setSearchMode('global')}
              className={`px-2 h-7 text-[11px] font-medium transition-colors ${
                searchMode === 'global'
                  ? 'bg-blue-600 text-white'
                  : 'bg-white dark:bg-zinc-900 text-slate-600 dark:text-zinc-400'
              }`}
            >
              全局搜索
            </button>
          </div>

          <div className="relative flex-1 min-w-[120px]">
            <Search className="h-3.5 w-3.5 text-slate-400 absolute left-2.5 top-1/2 -translate-y-1/2 pointer-events-none" />
            <input
              value={searchInput}
              onChange={(e) => {
                setSearchInput(e.target.value);
                if (!e.target.value.trim()) setGlobalResults(null);
              }}
              placeholder={
                searchMode === 'global'
                  ? isGdrive
                    ? '按回车秒搜全盘目录树...'
                    : '按回车递归搜索当前目录...'
                  : '过滤当前目录...'
              }
              className="w-full h-7 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 pl-7 pr-6 text-xs text-slate-800 dark:text-zinc-100 placeholder-slate-400 focus:border-blue-500 focus:outline-none"
            />
            {searchInput && (
              <button
                type="button"
                onClick={() => {
                  setSearchInput('');
                  setGlobalResults(null);
                }}
                className="absolute right-1.5 top-1/2 -translate-y-1/2 text-slate-400 hover:text-slate-600"
              >
                <X className="h-3 w-3" />
              </button>
            )}
          </div>

          {searchMode === 'global' && (
            <button
              type="submit"
              disabled={searchingGlobal || !searchInput.trim()}
              className={`${btnGhostCls} h-7`}
            >
              {searchingGlobal ? <Loader2 className="h-3 w-3 animate-spin" /> : '搜索'}
            </button>
          )}

          <select
            value={kindFilter}
            onChange={(e) => setKindFilter(e.target.value)}
            className="h-7 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2 text-xs text-slate-700 dark:text-zinc-300"
          >
            <option value="all">全部类型</option>
            <option value="dir">文件夹</option>
            <option value="video">视频</option>
            <option value="strm">STRM</option>
            <option value="subtitle">字幕</option>
            <option value="image">图片</option>
            <option value="text">文本/NFO</option>
          </select>
        </form>

        <div className="flex flex-wrap items-center gap-1.5 shrink-0">
          {!readOnly && (
            <button
              type="button"
              onClick={() => {
                setMkdirName('');
                setShowMkdir(true);
              }}
              className={btnGhostCls}
            >
              <FolderPlus className="h-3.5 w-3.5" />
              新建文件夹
            </button>
          )}
          {isGdrive ? (
            <>
              <button
                type="button"
                disabled={!listing}
                onClick={() => setShowCompareStrm(true)}
                className={btnGhostCls}
              >
                <GitCompare className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400" />
                对照 STRM
              </button>
              <button
                type="button"
                disabled={busyAction || !listing}
                onClick={() => void handleNotifyRefresh(true, false)}
                className={btnGhostCls}
              >
                <RefreshCw className="h-3 w-3" />
                刷 Rclone
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                disabled={!listing}
                onClick={() => setShowLocalOrganize(true)}
                className={btnGhostCls}
              >
                <Wrench className="h-3.5 w-3.5 text-amber-600 dark:text-amber-400" />
                目录整理
              </button>
              <button
                type="button"
                disabled={busyAction || !listing}
                onClick={() => void handleNotifyRefresh(false, true)}
                className={btnGhostCls}
              >
                <RefreshCw className="h-3 w-3" />
                刷 Emby
              </button>
            </>
          )}
        </div>
      </div>

      {/* Global Search Active Notice */}
      {globalResults && (
        <div className="flex items-center justify-between gap-2 px-3.5 py-1.5 border-b border-indigo-100 dark:border-indigo-900/50 bg-indigo-50/50 dark:bg-indigo-950/20 text-xs text-indigo-700 dark:text-indigo-300">
          <span>
            全局搜索「{globalResults.query}」找到 {globalResults.entries.length} 项
            {globalResults.truncated ? '（仅展示前 200 项）' : ''}
          </span>
          <button
            type="button"
            onClick={() => {
              setGlobalResults(null);
              setSearchInput('');
              setSearchMode('local');
            }}
            className="underline hover:no-underline"
          >
            返回目录浏览
          </button>
        </div>
      )}

      {/* Error Banner */}
      {error && (
        <div className="px-3.5 py-2.5 bg-red-50 dark:bg-red-950/40 border-b border-red-200 dark:border-red-900/60 text-xs text-red-600 dark:text-red-300">
          {error}
        </div>
      )}

      {/* Main File Table (supports Blank-Area Right-Click & Cross-Pane Drop, zero layout-shift!) */}
      <div className="relative flex-1 min-w-0">
        {dropHighlight && (
          <div
            className={`pointer-events-none absolute top-0 inset-x-0 z-20 px-3.5 py-1.5 text-xs font-medium shadow-sm flex items-center justify-between gap-2 ${
              dropHighlight.forbidden
                ? 'bg-amber-500/95 text-white'
                : 'bg-blue-600/95 text-white'
            }`}
          >
            <span className="truncate">{dropHighlight.label}</span>
          </div>
        )}
        <div
          onContextMenu={openBlankContextMenu}
          onDragOver={(e) => {
            if (listing && dragPayload && dragPayload.srcPaneId !== paneId) {
              handleDragOverTarget(e, '__pane__', listing.current_path, listing.current_id);
            }
          }}
          onDragLeave={(e) => {
            if (!e.currentTarget.contains(e.relatedTarget as Node)) {
              setDropHighlight((cur) => (cur?.targetKey === '__pane__' ? null : cur));
            }
          }}
          onDrop={(e) => {
            if (listing && dragPayload && dragPayload.srcPaneId !== paneId) {
              handleDropOnTarget(e, listing.current_path, listing.current_id);
            }
          }}
          className="overflow-x-auto max-h-[62vh] min-h-[260px] overflow-y-auto select-none"
        >
        <table className="w-full table-fixed border-collapse text-left">
          <thead className="sticky top-0 z-10 bg-slate-50/95 dark:bg-zinc-900/95 border-b border-slate-200 dark:border-zinc-800">
            <tr className="text-[11px] font-semibold text-slate-500 dark:text-zinc-400">
              <th className="w-9 px-3 py-2.5">
                <input
                  type="checkbox"
                  checked={displayedEntries.length > 0 && selectedIds.size === displayedEntries.length}
                  onChange={toggleSelectAll}
                  className="rounded border-slate-300 text-blue-600"
                />
              </th>
              <th className="w-auto px-2 py-2.5">
                <button
                  type="button"
                  onClick={() => toggleSort('name')}
                  className="inline-flex items-center gap-1 hover:text-slate-800 dark:hover:text-zinc-200"
                >
                  名称
                  {sortKey === 'name' ? (
                    sortAsc ? (
                      <ArrowUp className="h-3 w-3" />
                    ) : (
                      <ArrowDown className="h-3 w-3" />
                    )
                  ) : (
                    <ArrowUpDown className="h-3 w-3 opacity-40" />
                  )}
                </button>
              </th>
              <th className="w-20 px-2 py-2.5 text-right whitespace-nowrap">
                <button
                  type="button"
                  onClick={() => toggleSort('size')}
                  className="inline-flex items-center gap-1 hover:text-slate-800 dark:hover:text-zinc-200"
                >
                  大小
                  {sortKey === 'size' &&
                    (sortAsc ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
                </button>
              </th>
              {!compact && (
                <th className="w-36 px-2 py-2.5 whitespace-nowrap">
                  <button
                    type="button"
                    onClick={() => toggleSort('modified_time')}
                    className="inline-flex items-center gap-1 hover:text-slate-800 dark:hover:text-zinc-200"
                  >
                    修改时间
                    {sortKey === 'modified_time' &&
                      (sortAsc ? <ArrowUp className="h-3 w-3" /> : <ArrowDown className="h-3 w-3" />)}
                  </button>
                </th>
              )}
              <th className="w-24 px-2.5 py-2.5 text-right whitespace-nowrap">操作</th>
            </tr>
          </thead>
          <tbody className="divide-y divide-slate-100 dark:divide-zinc-800/70 text-[13px]">
            {loading && displayedEntries.length === 0 ? (
              <tr>
                <td colSpan={compact ? 4 : 5} className="py-14 text-center text-xs text-slate-400">
                  <Loader2 className="h-5 w-5 animate-spin mx-auto mb-2 text-blue-500" />
                  正在读取目录...
                </td>
              </tr>
            ) : displayedEntries.length === 0 ? (
              <tr>
                <td colSpan={compact ? 4 : 5} className="py-14 text-center text-xs text-slate-400">
                  {searchInput.trim() ? '没有匹配的文件或文件夹' : '当前目录为空（右键可新建文件夹）'}
                </td>
              </tr>
            ) : (
              displayedEntries.map((entry, idx) => {
                const checked = selectedIds.has(entry.id);
                const rowKey = `dir:${entry.id}`;
                const isDropFolder = entry.is_dir && dropHighlight?.targetKey === rowKey;
                return (
                  <tr
                    key={entry.id}
                    draggable={!busyAction}
                    onClick={(e) => handleRowSelect(idx, entry, e, false)}
                    onDoubleClick={() => handleOpenEntry(entry)}
                    onContextMenu={(e) => openRowContextMenu(e, idx, entry)}
                    onDragStart={(e) => handleRowDragStart(e, idx, entry)}
                    onDragEnd={handleRowDragEnd}
                    onDragOver={(e) => {
                      if (entry.is_dir && dragPayload) {
                        handleDragOverTarget(e, rowKey, entry.path, entry.id);
                      }
                    }}
                    onDragLeave={(e) => {
                      if (entry.is_dir && !e.currentTarget.contains(e.relatedTarget as Node)) {
                        setDropHighlight((cur) => (cur?.targetKey === rowKey ? null : cur));
                      }
                    }}
                    onDrop={(e) => {
                      if (entry.is_dir && dragPayload) {
                        handleDropOnTarget(e, entry.path, entry.id);
                      }
                    }}
                    className={`group/row cursor-pointer transition-colors ${
                      isDropFolder
                        ? 'bg-blue-100/80 dark:bg-blue-900/50 outline outline-2 -outline-offset-2 outline-blue-500'
                        : checked
                          ? 'bg-blue-50/70 dark:bg-blue-950/35'
                          : 'hover:bg-slate-50/80 dark:hover:bg-zinc-800/50'
                    }`}
                  >
                    <td
                      className="px-3 py-2 align-middle"
                      onClick={(e) => {
                        e.stopPropagation();
                        handleRowSelect(idx, entry, e, true);
                      }}
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={() => {}}
                        className="rounded border-slate-300 text-blue-600 pointer-events-none"
                      />
                    </td>
                    <td className="px-2 py-2 align-middle min-w-0 overflow-hidden">
                      <div className="flex items-start gap-2 text-left min-w-0 w-full">
                        <span className="mt-0.5 shrink-0">
                          <EntryIcon kind={entry.media_kind} isDir={entry.is_dir} />
                        </span>
                        <span className="min-w-0 flex-1 overflow-hidden">
                          <span
                            className={`block truncate font-medium ${
                              checked
                                ? 'text-blue-700 dark:text-blue-300'
                                : 'text-slate-800 dark:text-zinc-200 group-hover/row:text-blue-600 dark:group-hover/row:text-blue-400'
                            }`}
                            title={`${entry.name}（双击${entry.is_dir ? '进入' : '预览'} · 右键更多操作）`}
                          >
                            {entry.name}
                          </span>
                          {globalResults && (
                            <span
                              className="block truncate text-[11px] font-mono text-slate-400 dark:text-zinc-500"
                              title={entry.path}
                            >
                              {entry.path}
                            </span>
                          )}
                          {!globalResults && entry.strm_target && (
                            <span
                              className="block truncate text-[11px] font-mono text-emerald-600/80 dark:text-emerald-400/75"
                              title={entry.strm_target}
                            >
                              → {entry.strm_target}
                            </span>
                          )}
                        </span>
                      </div>
                    </td>
                    <td className="px-2 py-2 align-middle text-right font-mono text-xs text-slate-500 dark:text-zinc-400 whitespace-nowrap">
                      {entry.is_dir ? '-' : formatBytes(entry.size)}
                    </td>
                    {!compact && (
                      <td className="px-2 py-2 align-middle font-mono text-[11px] text-slate-400 dark:text-zinc-500 whitespace-nowrap">
                        {formatUnixTime(entry.modified_time)}
                      </td>
                    )}
                    <td
                      className="px-2.5 py-2 align-middle text-right whitespace-nowrap"
                      onClick={(e) => e.stopPropagation()}
                      onDoubleClick={(e) => e.stopPropagation()}
                    >
                      <div className="inline-flex items-center justify-end gap-1">
                        <button
                          type="button"
                          onClick={() => handleOpenEntry(entry)}
                          title={entry.is_dir ? '进入文件夹' : '预览 / 编辑'}
                          className="h-6 w-6 inline-flex items-center justify-center rounded border border-transparent hover:border-slate-200 dark:hover:border-zinc-700 hover:bg-white dark:hover:bg-zinc-800 text-slate-500 hover:text-blue-600 dark:text-zinc-400 dark:hover:text-blue-400"
                        >
                          {entry.is_dir ? (
                            <FolderOpen className="h-3.5 w-3.5" />
                          ) : (
                            <Eye className="h-3.5 w-3.5" />
                          )}
                        </button>
                        {!readOnly && (
                          <>
                            <button
                              type="button"
                              onClick={() => {
                                setRenameTarget(entry);
                                setRenameDraft(entry.name);
                              }}
                              title="重命名 (F2)"
                              className="h-6 w-6 inline-flex items-center justify-center rounded border border-transparent hover:border-slate-200 dark:hover:border-zinc-700 hover:bg-white dark:hover:bg-zinc-800 text-slate-500 hover:text-blue-600 dark:text-zinc-400 dark:hover:text-blue-400"
                            >
                              <Edit3 className="h-3.5 w-3.5" />
                            </button>
                            <button
                              type="button"
                              onClick={() => void handleDelete([entry])}
                              title={isGdrive ? '移入回收站 (Del)' : '删除 (Del)'}
                              className="h-6 w-6 inline-flex items-center justify-center rounded border border-transparent hover:border-red-200 dark:hover:border-red-900 hover:bg-red-50 dark:hover:bg-red-950/40 text-slate-500 hover:text-red-600 dark:text-zinc-400 dark:hover:text-red-400"
                            >
                              <Trash2 className="h-3.5 w-3.5" />
                            </button>
                          </>
                        )}
                      </div>
                    </td>
                  </tr>
                );
              })
            )}
          </tbody>
        </table>
        </div>
      </div>

      {/* Multi-Select Batch Action Bar (anchored below table so clicking/double-clicking never shifts rows!) */}
      {selectedItems.length > 0 && (
        <div className="flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 border-t border-blue-200/80 dark:border-blue-900/60 bg-blue-50/75 dark:bg-blue-950/35">
          <div className="flex items-center gap-2 text-xs font-medium text-blue-700 dark:text-blue-300">
            <span>已选 {selectedItems.length} 项</span>
            <button
              type="button"
              onClick={() => {
                setSelectedIds(new Set());
                anchorIdxRef.current = null;
              }}
              className="text-[11px] underline hover:no-underline"
            >
              取消全选
            </button>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {isGdrive && (
              <button
                type="button"
                onClick={() => setShowSyncModal(true)}
                className={btnGhostCls}
              >
                <FolderSync className="h-3.5 w-3.5 text-emerald-600 dark:text-emerald-400" />
                同步
              </button>
            )}
            {!readOnly && (
              <button
                type="button"
                onClick={() => setShowBatchRename(true)}
                className={btnGhostCls}
              >
                <Wand2 className="h-3.5 w-3.5 text-blue-600 dark:text-blue-400" />
                智能重命名
              </button>
            )}
            <button
              type="button"
              disabled={busyAction}
              onClick={() => setTransferAction('copy')}
              className={btnGhostCls}
            >
              <Copy className="h-3.5 w-3.5" />
              复制
            </button>
            {!readOnly && (
              <button
                type="button"
                disabled={busyAction}
                onClick={() => setTransferAction('move')}
                className={btnGhostCls}
              >
                <MoveRight className="h-3.5 w-3.5" />
                移动
              </button>
            )}
            {canTransferToPeer && peerLocation && (
              <>
                <button
                  type="button"
                  disabled={busyAction}
                  onClick={() =>
                    void handleTransferSelectedTo('copy', {
                      medium: peerLocation.medium,
                      drive_id: peerLocation.driveId,
                      path: peerLocation.path,
                      folder_id: peerLocation.folderId,
                    })
                  }
                  className={btnGhostCls}
                  title={`复制到对侧目录：${peerLocation.path}`}
                >
                  <ArrowLeftRight className="h-3.5 w-3.5 text-emerald-600" />
                  复制到对侧
                </button>
                {!readOnly && (
                  <button
                    type="button"
                    disabled={busyAction}
                    onClick={() =>
                      void handleTransferSelectedTo('move', {
                        medium: peerLocation.medium,
                        drive_id: peerLocation.driveId,
                        path: peerLocation.path,
                        folder_id: peerLocation.folderId,
                      })
                    }
                    className={btnGhostCls}
                    title={`移动到对侧目录：${peerLocation.path}`}
                  >
                    <MoveRight className="h-3.5 w-3.5 text-indigo-600" />
                    移动到对侧
                  </button>
                )}
              </>
            )}
            {!readOnly && (
              <button
                type="button"
                disabled={busyAction}
                onClick={() => void handleDelete(selectedItems)}
                className={btnDangerCls}
              >
                <Trash2 className="h-3.5 w-3.5" />
                {isGdrive ? '移入回收站' : '删除'}
              </button>
            )}
          </div>
        </div>
      )}

      {/* Footer Status Bar */}
      <div className="flex items-center justify-between gap-2 px-3.5 py-1.5 border-t border-slate-100 dark:border-zinc-800/80 bg-slate-50/60 dark:bg-zinc-950/40 text-[11px] text-slate-500 dark:text-zinc-400">
        <span className="truncate">
          共 {displayedEntries.length} 项（文件夹 {displayedEntries.filter((e) => e.is_dir).length}，文件{' '}
          {displayedEntries.filter((e) => !e.is_dir).length}）
          {!compact && ' · Ctrl/Shift 多选 · 双击打开 · 右键菜单 · 支持拖拽'}
        </span>
        <span className="font-mono truncate max-w-[45%] shrink-0" title={listing?.current_path || ''}>
          {listing?.current_path || '-'}
        </span>
      </div>

      {/* Portal Right-Click Context Menu */}
      {ctxMenu &&
        createPortal(
          <div
            ref={ctxMenuRef}
            style={{ left: ctxMenu.x, top: ctxMenu.y }}
            className="fixed z-[90] w-52 rounded-lg border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 shadow-xl py-1.5 text-xs text-slate-700 dark:text-zinc-200 select-none"
          >
            {ctxMenu.kind === 'item' && ctxMenu.targetEntry ? (
              <>
                {selectedItems.length <= 1 && (
                  <button
                    type="button"
                    onClick={() => {
                      const entry = ctxMenu.targetEntry!;
                      setCtxMenu(null);
                      handleOpenEntry(entry);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-blue-50 dark:hover:bg-blue-950/50 hover:text-blue-600 dark:hover:text-blue-400 text-left"
                  >
                    {ctxMenu.targetEntry.is_dir ? (
                      <>
                        <FolderOpen className="h-3.5 w-3.5" /> 打开文件夹
                      </>
                    ) : (
                      <>
                        <Eye className="h-3.5 w-3.5" /> 预览 / 编辑
                      </>
                    )}
                  </button>
                )}

                {selectedItems.length > 1 && (
                  <div className="px-3 py-1 text-[11px] font-semibold text-blue-600 dark:text-blue-400">
                    已选 {selectedItems.length} 项批量操作
                  </div>
                )}

                {isGdrive && (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      setShowSyncModal(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-emerald-50 dark:hover:bg-emerald-950/40 text-emerald-700 dark:text-emerald-300 text-left font-medium"
                  >
                    <FolderSync className="h-3.5 w-3.5" /> 同步到本地...
                  </button>
                )}

                <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />

                <button
                  type="button"
                  onClick={() => {
                    setCtxMenu(null);
                    setTransferAction('copy');
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                >
                  <Copy className="h-3.5 w-3.5" /> 复制到...
                </button>
                {!readOnly && (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      setTransferAction('move');
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <MoveRight className="h-3.5 w-3.5" /> 移动到...
                  </button>
                )}

                {canTransferToPeer && peerLocation && (
                  <>
                    <button
                      type="button"
                      onClick={() => {
                        setCtxMenu(null);
                        void handleTransferSelectedTo('copy', {
                          medium: peerLocation.medium,
                          drive_id: peerLocation.driveId,
                          path: peerLocation.path,
                          folder_id: peerLocation.folderId,
                        });
                      }}
                      className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                    >
                      <ArrowLeftRight className="h-3.5 w-3.5 text-emerald-600" /> 复制到对侧栏
                    </button>
                    {!readOnly && (
                      <button
                        type="button"
                        onClick={() => {
                          setCtxMenu(null);
                          void handleTransferSelectedTo('move', {
                            medium: peerLocation.medium,
                            drive_id: peerLocation.driveId,
                            path: peerLocation.path,
                            folder_id: peerLocation.folderId,
                          });
                        }}
                        className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                      >
                        <MoveRight className="h-3.5 w-3.5 text-indigo-600" /> 移动到对侧栏
                      </button>
                    )}
                  </>
                )}

                {!readOnly && (
                  <>
                    <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />
                    {selectedItems.length <= 1 && (
                      <button
                        type="button"
                        onClick={() => {
                          const entry = ctxMenu.targetEntry!;
                          setCtxMenu(null);
                          setRenameTarget(entry);
                          setRenameDraft(entry.name);
                        }}
                        className="w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                      >
                        <span className="flex items-center gap-2">
                          <Edit3 className="h-3.5 w-3.5" /> 重命名
                        </span>
                        <span className="text-[10px] text-slate-400">F2</span>
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => {
                        setCtxMenu(null);
                        setShowBatchRename(true);
                      }}
                      className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                    >
                      <Wand2 className="h-3.5 w-3.5 text-blue-600 dark:text-blue-400" /> 智能批量重命名...
                    </button>
                  </>
                )}

                <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />

                {isGdrive ? (
                  <button
                    type="button"
                    onClick={() => {
                      const paths = selectedItems.map((i) => i.path);
                      setCtxMenu(null);
                      void handleNotifyRefresh(true, false, paths);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <RefreshCw className="h-3.5 w-3.5" /> 刷 Rclone 缓存
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => {
                      const paths = selectedItems.map((i) => i.path);
                      setCtxMenu(null);
                      void handleNotifyRefresh(false, true, paths);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <RefreshCw className="h-3.5 w-3.5" /> 刷 Emby 媒体库
                  </button>
                )}

                <button
                  type="button"
                  onClick={() => {
                    const p = ctxMenu.targetEntry!.path;
                    setCtxMenu(null);
                    void handleCopyPath(p);
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                >
                  <ClipboardCopy className="h-3.5 w-3.5" /> 复制路径
                </button>

                {!readOnly && (
                  <>
                    <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />
                    <button
                      type="button"
                      onClick={() => {
                        const batch = [...selectedItems];
                        setCtxMenu(null);
                        void handleDelete(batch);
                      }}
                      className="w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-red-50 dark:hover:bg-red-950/50 text-red-600 dark:text-red-400 text-left"
                    >
                      <span className="flex items-center gap-2">
                        <Trash2 className="h-3.5 w-3.5" /> {isGdrive ? '移入回收站' : '删除'}
                      </span>
                      <span className="text-[10px] opacity-70">Del</span>
                    </button>
                  </>
                )}
              </>
            ) : (
              /* Blank area context menu */
              <>
                <button
                  type="button"
                  onClick={() => {
                    setCtxMenu(null);
                    void refreshCurrent(false);
                  }}
                  className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                >
                  <RefreshCw className="h-3.5 w-3.5" /> 刷新列表
                </button>
                {isGdrive && (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      void refreshCurrent(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <Radio className="h-3.5 w-3.5 text-blue-500" /> 实时刷新 (API)
                  </button>
                )}
                {!readOnly && (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      setMkdirName('');
                      setShowMkdir(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <FolderPlus className="h-3.5 w-3.5" /> 新建文件夹
                  </button>
                )}
                <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />
                <button
                  type="button"
                  onClick={() => {
                    setCtxMenu(null);
                    toggleSelectAll();
                  }}
                  className="w-full flex items-center justify-between gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                >
                  <span className="flex items-center gap-2">
                    <CheckSquare className="h-3.5 w-3.5" />
                    {selectedIds.size === displayedEntries.length && displayedEntries.length > 0
                      ? '取消全选'
                      : '全选当前列表'}
                  </span>
                  <span className="text-[10px] text-slate-400">Ctrl+A</span>
                </button>
                <div className="my-1 border-t border-slate-100 dark:border-zinc-800" />
                {isGdrive ? (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      setShowCompareStrm(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <GitCompare className="h-3.5 w-3.5 text-emerald-600" /> 对照本地 STRM
                  </button>
                ) : (
                  <button
                    type="button"
                    onClick={() => {
                      setCtxMenu(null);
                      setShowLocalOrganize(true);
                    }}
                    className="w-full flex items-center gap-2 px-3 py-1.5 hover:bg-slate-100 dark:hover:bg-zinc-800 text-left"
                  >
                    <Wrench className="h-3.5 w-3.5 text-amber-600" /> 本地目录整理
                  </button>
                )}
              </>
            )}
          </div>,
          document.body
        )}

      {/* Inline Mkdir Modal */}
      {showMkdir && (
        <Modal
          title="新建文件夹"
          widthCls="max-w-sm"
          onClose={() => !mkdirBusy && setShowMkdir(false)}
          footer={
            <>
              <button type="button" onClick={() => setShowMkdir(false)} disabled={mkdirBusy} className={btnSecondaryCls}>
                取消
              </button>
              <button
                type="button"
                disabled={mkdirBusy || !mkdirName.trim()}
                onClick={(e) => void handleMkdir(e)}
                className={btnPrimaryCls}
              >
                {mkdirBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                创建
              </button>
            </>
          }
        >
          <form onSubmit={(e) => void handleMkdir(e)}>
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400 mb-1.5">文件夹名称</label>
            <input
              value={mkdirName}
              onChange={(e) => setMkdirName(e.target.value)}
              autoFocus
              placeholder="输入名称"
              className={inputCls}
            />
          </form>
        </Modal>
      )}

      {/* Inline Single Rename Modal */}
      {renameTarget && (
        <Modal
          title="重命名"
          widthCls="max-w-md"
          onClose={() => !renameBusy && setRenameTarget(null)}
          footer={
            <>
              <button type="button" onClick={() => setRenameTarget(null)} disabled={renameBusy} className={btnSecondaryCls}>
                取消
              </button>
              <button
                type="button"
                disabled={renameBusy || !renameDraft.trim() || renameDraft.trim() === renameTarget.name}
                onClick={(e) => void handleSingleRename(e)}
                className={btnPrimaryCls}
              >
                {renameBusy && <Loader2 className="h-3.5 w-3.5 animate-spin" />}
                确定
              </button>
            </>
          }
        >
          <form onSubmit={(e) => void handleSingleRename(e)} className="space-y-2">
            <label className="block text-xs font-medium text-slate-600 dark:text-zinc-400">新名称</label>
            <input
              value={renameDraft}
              onChange={(e) => setRenameDraft(e.target.value)}
              autoFocus
              className={`${inputCls} font-mono`}
            />
          </form>
        </Modal>
      )}

      {/* Feature Modals */}
      {previewTarget && activeMedium && (
        <PreviewEditModal
          medium={activeMedium.medium}
          driveId={activeMedium.drive_id}
          item={previewTarget}
          readOnly={readOnly}
          onClose={() => setPreviewTarget(null)}
          onSaved={() => void refreshCurrent(false)}
          notify={notify}
        />
      )}

      {showBatchRename && activeMedium && selectedItems.length > 0 && (
        <BatchRenameModal
          medium={activeMedium.medium}
          driveId={activeMedium.drive_id}
          items={selectedItems}
          onClose={() => setShowBatchRename(false)}
          onDone={() => void refreshCurrent(false)}
          notify={notify}
        />
      )}

      {transferAction && activeMedium && selectedItems.length > 0 && (
        <TargetDirPickerModal
          action={transferAction}
          itemCount={selectedItems.length}
          media={media}
          initialMediumId={peerLocation?.mediumId || activeMedium.id}
          onClose={() => setTransferAction(null)}
          onConfirm={(target) => handleTransferSelectedTo(transferAction, target)}
        />
      )}

      {showSyncModal && activeMedium && isGdrive && selectedItems.length > 0 && (
        <SyncCloudModal
          driveId={activeMedium.drive_id}
          selectedItems={selectedItems}
          tasks={tasks}
          defaultOutputDir={suggestedLocalOutputDir}
          onClose={() => setShowSyncModal(false)}
          onDone={onAnyPaneShouldReload}
          notify={notify}
        />
      )}

      {showCompareStrm && activeMedium && isGdrive && listing && (
        <CompareStrmModal
          driveId={activeMedium.drive_id}
          folderId={listing.current_id}
          cloudPath={listing.current_path}
          tasks={tasks}
          onClose={() => setShowCompareStrm(false)}
          notify={notify}
        />
      )}

      {showLocalOrganize && activeMedium && !isGdrive && listing && (
        <LocalOrganizeModal
          rootPath={listing.current_path}
          onClose={() => setShowLocalOrganize(false)}
          onDone={() => void refreshCurrent(false)}
          notify={notify}
        />
      )}
    </div>
  );
}

// ============================================================================
// Main FileManagerPanel (Single / Dual-Pane Orchestrator + Shared Drag State)
// ============================================================================

export function FileManagerPanel({
  tasks,
  drives,
  notify,
}: {
  tasks: SyncTask[];
  drives: DriveRecord[];
  onRefreshAll?: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
}) {
  const [media, setMedia] = useState<FmStorageMedium[]>([]);
  const [loadingMedia, setLoadingMedia] = useState(true);
  const [dualPane, setDualPane] = useState(false);
  const [showAddRoot, setShowAddRoot] = useState(false);
  const [activePaneId, setActivePaneId] = useState<'left' | 'right'>('left');

  const [leftLoc, setLeftLoc] = useState<PaneLocation | null>(null);
  const [rightLoc, setRightLoc] = useState<PaneLocation | null>(null);
  const [dragPayload, setDragPayload] = useState<FmDragPayload | null>(null);
  const [reloadSignal, setReloadSignal] = useState(0);

  const loadMedia = useCallback(async () => {
    setLoadingMedia(true);
    try {
      const list = await api.fmListMedia();
      setMedia(list);
    } catch (e: any) {
      notify('error', e.message || '加载存储介质失败');
    } finally {
      setLoadingMedia(false);
    }
  }, [notify]);

  useEffect(() => {
    void loadMedia();
  }, [loadMedia, drives.length, tasks.length]);

  const defaultLeftId = useMemo(() => {
    const gd = media.find((m) => m.medium === 'gdrive');
    return gd?.id || media[0]?.id || '';
  }, [media]);

  const defaultRightId = useMemo(() => {
    const local = media.find((m) => m.medium === 'local');
    return local?.id || media[1]?.id || media[0]?.id || '';
  }, [media]);

  const triggerReloadBoth = useCallback(() => {
    setReloadSignal((n) => n + 1);
  }, []);

  return (
    <div className="space-y-4">
      {/* Top Toolbar */}
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h2 className="text-base font-semibold text-slate-900 dark:text-zinc-100">文件管理</h2>
          <p className="text-xs text-slate-500 dark:text-zinc-400 mt-0.5">
            统一管理本地目录、挂载目录与 Google Drive，支持右键菜单、Ctrl/Shift 多选、拖放传档、批量重命名与完整同步。
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="inline-flex rounded-md border border-slate-300 dark:border-zinc-700 overflow-hidden bg-white dark:bg-zinc-900">
            <button
              type="button"
              onClick={() => {
                setDualPane(false);
                setActivePaneId('left');
              }}
              className={`inline-flex items-center gap-1.5 h-8 px-3 text-xs font-medium transition-colors ${
                !dualPane
                  ? 'bg-blue-600 text-white'
                  : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800'
              }`}
            >
              <PanelTop className="h-3.5 w-3.5" />
              单栏浏览
            </button>
            <button
              type="button"
              onClick={() => setDualPane(true)}
              className={`inline-flex items-center gap-1.5 h-8 px-3 text-xs font-medium transition-colors ${
                dualPane
                  ? 'bg-blue-600 text-white'
                  : 'text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800'
              }`}
            >
              <Columns2 className="h-3.5 w-3.5" />
              双栏分屏
            </button>
          </div>

          <button
            type="button"
            onClick={() => setShowAddRoot(true)}
            className={`${btnSecondaryCls} h-8 text-xs`}
          >
            <FolderPlus className="h-3.5 w-3.5" />
            添加本地目录
          </button>

          <button
            type="button"
            disabled={loadingMedia}
            onClick={() => void loadMedia()}
            className={`${btnSecondaryCls} h-8 text-xs`}
          >
            <RefreshCw className={`h-3.5 w-3.5 ${loadingMedia ? 'animate-spin' : ''}`} />
            刷新介质
          </button>
        </div>
      </div>

      {/* Panes */}
      {loadingMedia && media.length === 0 ? (
        <div className="py-20 text-center text-xs text-slate-400">
          <Loader2 className="h-5 w-5 animate-spin mx-auto mb-2 text-blue-500" />
          正在扫描本地与网盘存储介质...
        </div>
      ) : media.length === 0 ? (
        <div className="rounded-lg border border-slate-200 dark:border-zinc-800 bg-white dark:bg-zinc-900 p-10 text-center text-xs text-slate-400">
          暂未检测到可用存储介质，请先添加本地目录或接入 Google Drive 网盘。
        </div>
      ) : (
        <div className={dualPane ? 'grid grid-cols-1 xl:grid-cols-2 gap-4' : 'grid grid-cols-1 gap-4'}>
          <FilePane
            paneId="left"
            paneLabel={dualPane ? '左侧' : undefined}
            isActivePane={activePaneId === 'left'}
            onActivatePane={() => setActivePaneId('left')}
            media={media}
            tasks={tasks}
            initialMediumId={defaultLeftId}
            compact={dualPane}
            peerLocation={dualPane ? rightLoc : null}
            dragPayload={dragPayload}
            onDragPayloadChange={setDragPayload}
            reloadSignal={reloadSignal}
            onLocationChange={setLeftLoc}
            onAnyPaneShouldReload={triggerReloadBoth}
            onMediaChanged={loadMedia}
            notify={notify}
          />
          {dualPane && (
            <FilePane
              paneId="right"
              paneLabel="右侧"
              isActivePane={activePaneId === 'right'}
              onActivatePane={() => setActivePaneId('right')}
              media={media}
              tasks={tasks}
              initialMediumId={defaultRightId}
              compact={true}
              peerLocation={leftLoc}
              dragPayload={dragPayload}
              onDragPayloadChange={setDragPayload}
              reloadSignal={reloadSignal}
              onLocationChange={setRightLoc}
              onAnyPaneShouldReload={triggerReloadBoth}
              onMediaChanged={loadMedia}
              notify={notify}
            />
          )}
        </div>
      )}

      {showAddRoot && (
        <AddCustomRootModal
          onClose={() => setShowAddRoot(false)}
          onAdded={() => void loadMedia()}
          notify={notify}
        />
      )}
    </div>
  );
}
