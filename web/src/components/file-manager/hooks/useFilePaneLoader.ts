import React, { useCallback, useEffect, useRef, useState } from 'react';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types';
import { isAbortError } from '../../../api/client';
import { fileManagerApi } from '../../../api/filemanager';
import { getErrorMessage } from '../../../utils/error';
import type { PaneLocation } from '../fileManagerTypes';

export function useFilePaneLoader({
  activeMedium,
  reloadSignal,
  kindFilter,
  onLocationChange,
  onMediaChanged,
  notify,
  onResetSelection,
}: {
  activeMedium: FmStorageMedium | null;
  reloadSignal: number;
  kindFilter: string;
  onLocationChange: (loc: PaneLocation | null) => void;
  onMediaChanged: () => Promise<void>;
  notify: (type: 'success' | 'error' | 'info', text: string) => void;
  onResetSelection: () => void;
}) {
  const [listing, setListing] = useState<FmListResp | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [initializingRoot, setInitializingRoot] = useState(false);
  const [liveMode, setLiveMode] = useState(false);
  const loadDirAbortRef = useRef<AbortController | null>(null);
  const searchAbortRef = useRef<AbortController | null>(null);

  const [searchMode, setSearchMode] = useState<'local' | 'global'>('local');
  const [searchInput, setSearchInput] = useState('');
  const [globalResults, setGlobalResults] = useState<{
    query: string;
    truncated: boolean;
    entries: FmEntry[];
  } | null>(null);
  const [searchingGlobal, setSearchingGlobal] = useState(false);
  const [pathDraft, setPathDraft] = useState('');

  const isMissingRoot = Boolean(
    activeMedium && activeMedium.medium === 'local' && activeMedium.exists === false
  );

  const cancelGlobalSearch = useCallback(() => {
    searchAbortRef.current?.abort();
    searchAbortRef.current = null;
    setSearchingGlobal(false);
    setGlobalResults(null);
  }, []);

  useEffect(() => {
    return () => {
      loadDirAbortRef.current?.abort();
      searchAbortRef.current?.abort();
    };
  }, []);

  const loadDirectory = useCallback(
    async (m: FmStorageMedium, opts?: { path?: string; folderId?: string; live?: boolean }) => {
      loadDirAbortRef.current?.abort();
      cancelGlobalSearch();
      onResetSelection();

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
        const resp = await fileManagerApi.fmList(
          {
            medium: m.medium,
            drive_id: m.drive_id,
            path: m.medium === 'local' ? (opts?.path ?? m.root_path) : '',
            folder_id: m.medium === 'gdrive' ? (opts?.folderId ?? '') : '',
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
    [cancelGlobalSearch, liveMode, onLocationChange, onResetSelection]
  );

  const activeMediumId = activeMedium?.id;
  const activeMediumExists = activeMedium?.exists;
  const activeMediumRef = useRef(activeMedium);
  activeMediumRef.current = activeMedium;
  const listingRef = useRef(listing);
  listingRef.current = listing;
  const liveModeRef = useRef(liveMode);
  liveModeRef.current = liveMode;
  const loadDirectoryRef = useRef(loadDirectory);
  loadDirectoryRef.current = loadDirectory;

  // Reload when active medium switches or its existence changes
  useEffect(() => {
    cancelGlobalSearch();
    const medium = activeMediumRef.current;
    if (
      activeMediumId &&
      medium &&
      medium.id === activeMediumId &&
      medium.exists === activeMediumExists
    ) {
      setLiveMode(false);
      setSearchInput('');
      setSearchMode('local');
      void loadDirectoryRef.current(medium, {
        path: medium.medium === 'local' ? medium.root_path : '',
        folderId: '',
        live: false,
      });
    }
  }, [activeMediumId, activeMediumExists, cancelGlobalSearch]);

  // Reload when signaled by peer/self transfer
  useEffect(() => {
    const medium = activeMediumRef.current;
    const currentListing = listingRef.current;
    if (reloadSignal > 0 && medium && currentListing) {
      void loadDirectoryRef.current(medium, {
        path: currentListing.current_path,
        folderId: currentListing.current_id,
        live: liveModeRef.current,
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
      await fileManagerApi.fmInitRoot(activeMedium.root_path);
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
      cancelGlobalSearch();
      return;
    }
    searchAbortRef.current?.abort();
    const ctrl = new AbortController();
    searchAbortRef.current = ctrl;
    setSearchingGlobal(true);
    onResetSelection();
    try {
      const res = await fileManagerApi.fmSearch(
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
      if (searchAbortRef.current === ctrl) {
        notify('error', getErrorMessage(err, '全局搜索失败'));
      }
    } finally {
      if (searchAbortRef.current === ctrl) {
        setSearchingGlobal(false);
      }
    }
  };

  return {
    listing,
    loading,
    error,
    isMissingRoot,
    initializingRoot,
    liveMode,
    setLiveMode,
    searchMode,
    setSearchMode,
    searchInput,
    setSearchInput,
    globalResults,
    setGlobalResults,
    searchingGlobal,
    pathDraft,
    setPathDraft,
    loadDirectory,
    refreshCurrent,
    handleInitMissingRoot,
    handleGlobalSearch,
  };
}
