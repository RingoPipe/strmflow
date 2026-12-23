import { useCallback, useEffect, useRef, useState } from 'react';
import type { FmListResp, FmStorageMedium } from '../../../../types/filemanager';
import { isAbortError } from '../../../../api/client';
import { fileManagerApi } from '../../../../api/filemanager';
import { notify } from '../../../../stores/toastStore';
import { getErrorMessage } from '../../../../utils/error';
import type { PaneLocation } from '../../fileManagerTypes';
import { buildFmListRequest, buildPaneLocation, isMissingLocalRoot } from './helpers';
import type { LoadDirectoryOptions } from './types';

export function useFilePaneDirectoryLoader({
  activeMedium,
  reloadSignal,
  onLocationChange,
  onMediaChanged,
  onResetSelection,
  onCancelGlobalSearch,
  onResetSearch,
}: {
  activeMedium: FmStorageMedium | null;
  reloadSignal: number;
  onLocationChange: (loc: PaneLocation | null) => void;
  onMediaChanged: () => Promise<void>;
  onResetSelection: () => void;
  onCancelGlobalSearch: () => void;
  onResetSearch: () => void;
}) {
  const [listing, setListing] = useState<FmListResp | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState('');
  const [initializingRoot, setInitializingRoot] = useState(false);
  const [liveMode, setLiveMode] = useState(false);
  const [pathDraft, setPathDraft] = useState('');
  const loadDirAbortRef = useRef<AbortController | null>(null);

  useEffect(() => {
    return () => {
      loadDirAbortRef.current?.abort();
    };
  }, []);

  const loadDirectory = useCallback(
    async (m: FmStorageMedium, opts?: LoadDirectoryOptions) => {
      loadDirAbortRef.current?.abort();
      onCancelGlobalSearch();
      onResetSelection();

      if (isMissingLocalRoot(m)) {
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
        const resp = await fileManagerApi.fmList(buildFmListRequest(m, opts, liveMode), {
          signal: ctrl.signal,
        });
        if (loadDirAbortRef.current !== ctrl) return;
        setListing(resp);
        setPathDraft(resp.current_path);
        onLocationChange(buildPaneLocation(m, resp));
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
    [liveMode, onCancelGlobalSearch, onLocationChange, onResetSelection]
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
    onCancelGlobalSearch();
    const medium = activeMediumRef.current;
    if (
      activeMediumId &&
      medium &&
      medium.id === activeMediumId &&
      medium.exists === activeMediumExists
    ) {
      setLiveMode(false);
      onResetSearch();
      void loadDirectoryRef.current(medium, {
        path: medium.medium === 'local' ? medium.root_path : '',
        folderId: '',
        live: false,
      });
    }
  }, [activeMediumId, activeMediumExists, onCancelGlobalSearch, onResetSearch]);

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
      if (isMissingLocalRoot(activeMedium)) {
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
    [activeMedium, listing, liveMode, loadDirectory, onMediaChanged]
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
  }, [activeMedium, onMediaChanged]);

  return {
    listing,
    loading,
    error,
    initializingRoot,
    liveMode,
    setLiveMode,
    pathDraft,
    setPathDraft,
    loadDirectory,
    refreshCurrent,
    handleInitMissingRoot,
  };
}
