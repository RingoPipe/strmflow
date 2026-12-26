import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { FmStorageMedium } from '../../../types/filemanager';
import { isAbortError } from '../../../api/client';
import { fileManagerApi } from '../../../api/filemanager';
import { refreshConfig, useDrives, useTasks } from '../../../stores/appDomainsStore';
import { notify } from '../../../stores/toastStore';
import { getErrorMessage } from '../../../utils/error';
import type { FmDragPayload, PaneLocation } from '../fileManagerTypes';

export interface DefaultPaneMediumIds {
  leftId: string;
  rightId: string;
}

export function resolveDefaultPaneMediumIds(media: FmStorageMedium[]): DefaultPaneMediumIds {
  const gd = media.find((m) => m.medium === 'gdrive');
  const local = media.find((m) => m.medium === 'local');
  return {
    leftId: gd?.id || media[0]?.id || '',
    rightId: local?.id || media[1]?.id || media[0]?.id || '',
  };
}

export function useFileManagerPanelState() {
  const drives = useDrives();
  const tasks = useTasks();
  const [media, setMedia] = useState<FmStorageMedium[]>([]);
  const [loadingMedia, setLoadingMedia] = useState(true);
  const [dualPane, setDualPane] = useState(false);
  const [showAddRoot, setShowAddRoot] = useState(false);
  const [activePaneId, setActivePaneId] = useState<'left' | 'right'>('left');

  const [leftLoc, setLeftLoc] = useState<PaneLocation | null>(null);
  const [rightLoc, setRightLoc] = useState<PaneLocation | null>(null);
  const [dragPayload, setDragPayload] = useState<FmDragPayload | null>(null);
  const [reloadSignal, setReloadSignal] = useState(0);
  const mediaAbortRef = useRef<AbortController | null>(null);

  const loadMedia = useCallback(async () => {
    mediaAbortRef.current?.abort();
    const ctrl = new AbortController();
    mediaAbortRef.current = ctrl;
    setLoadingMedia(true);
    try {
      const list = await fileManagerApi.fmListMedia({ signal: ctrl.signal });
      if (mediaAbortRef.current !== ctrl || ctrl.signal.aborted) return;
      setMedia(list);
    } catch (e: unknown) {
      if (isAbortError(e) || ctrl.signal.aborted) return;
      if (mediaAbortRef.current === ctrl) {
        notify('error', getErrorMessage(e, '加载存储介质失败'));
      }
    } finally {
      if (mediaAbortRef.current === ctrl && !ctrl.signal.aborted) {
        setLoadingMedia(false);
      }
    }
  }, []);

  useEffect(() => {
    void loadMedia();
    return () => {
      mediaAbortRef.current?.abort();
      mediaAbortRef.current = null;
    };
  }, [loadMedia, drives.length, tasks.length]);

  const { leftId: defaultLeftId, rightId: defaultRightId } = useMemo(
    () => resolveDefaultPaneMediumIds(media),
    [media]
  );

  const triggerReloadBoth = useCallback(() => {
    setReloadSignal((n) => n + 1);
  }, []);

  const handleActivateLeftPane = useCallback(() => {
    setActivePaneId('left');
  }, []);

  const handleActivateRightPane = useCallback(() => {
    setActivePaneId('right');
  }, []);

  const handleSelectSinglePane = useCallback(() => {
    setDualPane(false);
    setActivePaneId('left');
    setRightLoc(null);
    setDragPayload(null);
  }, []);

  const handleSelectDualPane = useCallback(() => {
    setDualPane(true);
  }, []);

  const handleOpenAddRoot = useCallback(() => {
    setShowAddRoot(true);
  }, []);

  const handleCloseAddRoot = useCallback(() => {
    setShowAddRoot(false);
  }, []);

  const handleMediaChanged = useCallback(async () => {
    await Promise.all([loadMedia(), refreshConfig()]);
  }, [loadMedia]);

  const handleRootAdded = useCallback(() => {
    void handleMediaChanged();
  }, [handleMediaChanged]);

  const handleRefreshMedia = useCallback(() => {
    void loadMedia();
  }, [loadMedia]);

  return {
    media,
    loadingMedia,
    dualPane,
    showAddRoot,
    activePaneId,
    leftLoc,
    rightLoc,
    dragPayload,
    reloadSignal,
    defaultLeftId,
    defaultRightId,
    setLeftLoc,
    setRightLoc,
    setDragPayload,
    triggerReloadBoth,
    handleActivateLeftPane,
    handleActivateRightPane,
    handleSelectSinglePane,
    handleSelectDualPane,
    handleOpenAddRoot,
    handleCloseAddRoot,
    handleMediaChanged,
    handleRootAdded,
    handleRefreshMedia,
  };
}
