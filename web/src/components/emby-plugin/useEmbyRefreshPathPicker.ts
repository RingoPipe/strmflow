import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { fileManagerApi } from '../../api/filemanager';
import { type EmbyForceRefreshInspectResp, integrationsApi } from '../../api/integrations';
import { useAbortableRequest } from '../../hooks/useAbortableRequest';
import type { FmListResp, FmStorageMedium } from '../../types/filemanager';
import { getErrorMessage } from '../../utils/error';
import { isListingForMedium } from '../file-manager/modals/target-dir-picker/targetDirPickerTypes';
import {
  buildFmListRequest,
  filterDirectoriesByQuery,
  getSortedDirectories,
  resolveActiveMedium,
  selectPreferredMediumId,
} from './embyRefreshPathPickerHelpers';

export function useEmbyRefreshPathPicker(open: boolean) {
  const [media, setMedia] = useState<FmStorageMedium[]>([]);
  const [mediaErr, setMediaErr] = useState('');
  const [selectedMediumId, setSelectedMediumId] = useState('');
  const [listing, setListing] = useState<FmListResp | null>(null);
  const [searchQuery, setSearchQuery] = useState('');
  const [listErr, setListErr] = useState('');
  const [inspectResult, setInspectResult] = useState<EmbyForceRefreshInspectResp | null>(null);
  const [inspectLoading, setInspectLoading] = useState(false);
  const [inspectErr, setInspectErr] = useState('');

  const {
    loading: listLoading,
    run: runList,
    cancel: cancelList,
  } = useAbortableRequest({
    initialLoading: true,
  });

  useEffect(() => {
    if (!open) {
      setMediaErr('');
      setListErr('');
      setSearchQuery('');
      return;
    }
    const ctrl = new AbortController();
    setMediaErr('');
    void fileManagerApi
      .fmListMedia({ signal: ctrl.signal })
      .then((list) => {
        if (ctrl.signal.aborted) return;
        const safeList = Array.isArray(list) ? list : [];
        setMedia(safeList);
        setSelectedMediumId((prev) => selectPreferredMediumId(safeList, prev));
      })
      .catch((e: unknown) => {
        if (ctrl.signal.aborted) return;
        setMediaErr(getErrorMessage(e, '加载存储介质失败'));
      });
    return () => ctrl.abort();
  }, [open]);

  const activeMedium = useMemo(
    () => resolveActiveMedium(media, selectedMediumId),
    [media, selectedMediumId]
  );

  const loadDir = useCallback(
    (m: FmStorageMedium, path?: string, folderId?: string) => {
      setListing(null);
      setListErr('');
      return runList(
        (signal) => fileManagerApi.fmList(buildFmListRequest(m, path, folderId), { signal }),
        {
          onSuccess: (res) => setListing(res),
          onError: (e) => setListErr(getErrorMessage(e, '加载目录失败')),
        }
      );
    },
    [runList]
  );

  const activeMediumId = activeMedium?.id;
  const activeMediumRef = useRef(activeMedium);
  activeMediumRef.current = activeMedium;

  useEffect(() => {
    if (!open) {
      cancelList();
      return;
    }
    const medium = activeMediumRef.current;
    if (activeMediumId && medium && medium.id === activeMediumId) {
      void loadDir(medium);
    } else {
      cancelList();
      setListing(null);
    }
  }, [open, activeMediumId, cancelList, loadDir]);

  const listingMatchesMedium = isListingForMedium(activeMedium, listing);
  const currentPath = listingMatchesMedium && listing ? listing.current_path : '';

  useEffect(() => {
    if (!open || !currentPath) {
      setInspectResult(null);
      setInspectErr('');
      setInspectLoading(false);
      return;
    }
    const ctrl = new AbortController();
    setInspectLoading(true);
    setInspectErr('');
    const timer = window.setTimeout(() => {
      void integrationsApi
        .inspectEmbyForceRefresh(currentPath, { signal: ctrl.signal })
        .then((res) => {
          if (ctrl.signal.aborted) return;
          setInspectResult(res);
          setInspectLoading(false);
        })
        .catch((e: unknown) => {
          if (ctrl.signal.aborted) return;
          setInspectResult(null);
          setInspectErr(getErrorMessage(e, '探测失败'));
          setInspectLoading(false);
        });
    }, 150);
    return () => {
      window.clearTimeout(timer);
      ctrl.abort();
    };
  }, [open, currentPath]);

  const sortedDirs = useMemo(() => getSortedDirectories(listing), [listing]);
  const dirs = useMemo(
    () => filterDirectoriesByQuery(sortedDirs, searchQuery),
    [sortedDirs, searchQuery]
  );

  const handleMediumChange = (nextId: string) => {
    setListing(null);
    setListErr('');
    setSearchQuery('');
    setSelectedMediumId(nextId);
  };

  const handleNavigate = (path: string, folderId: string) => {
    setSearchQuery('');
    if (activeMedium) {
      void loadDir(activeMedium, path, folderId);
    }
  };

  return {
    media,
    selectedMediumId,
    listing,
    dirs,
    totalDirCount: sortedDirs.length,
    searchQuery,
    setSearchQuery,
    listLoading,
    err: mediaErr || listErr,
    currentPath,
    inspectResult,
    inspectLoading,
    inspectErr,
    handleMediumChange,
    handleNavigate,
  };
}
