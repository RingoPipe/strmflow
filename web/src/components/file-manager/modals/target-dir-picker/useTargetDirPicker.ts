import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type {
  FmListResp,
  FmMoveMigrationOpts,
  FmStorageMedium,
} from '../../../../types/filemanager';
import { fileManagerApi } from '../../../../api/filemanager';
import { useAbortableRequest } from '../../../../hooks/useAbortableRequest';
import { getErrorMessage } from '../../../../utils/error';
import { FILE_NAME_COLLATOR } from '../../hooks/filePaneEntries';
import {
  isListingForMedium,
  resolveInitialMediumId,
  type TargetDirSelection,
} from './targetDirPickerTypes';

export interface UseTargetDirPickerParams {
  media: FmStorageMedium[];
  initialMediumId?: string;
  onClose: () => void;
  onConfirm: (target: TargetDirSelection) => Promise<void>;
}

export function useTargetDirPicker({
  media,
  initialMediumId,
  onClose,
  onConfirm,
}: UseTargetDirPickerParams) {
  const [selectedMediumId, setSelectedMediumId] = useState(() =>
    resolveInitialMediumId(media, initialMediumId)
  );
  const activeMedium = useMemo(
    () => media.find((m) => m.id === selectedMediumId) || media[0],
    [media, selectedMediumId]
  );

  const [listing, setListing] = useState<FmListResp | null>(null);
  const [searchQuery, setSearchQuery] = useState('');
  const { loading, run, cancel } = useAbortableRequest({ initialLoading: Boolean(activeMedium) });
  const [submitting, setSubmitting] = useState(false);
  const [err, setErr] = useState('');

  const loadDir = useCallback(
    (m: FmStorageMedium, path?: string, folderId?: string) => {
      setListing(null);
      setErr('');
      return run(
        (signal) =>
          fileManagerApi.fmList(
            {
              medium: m.medium,
              drive_id: m.drive_id,
              path: m.medium === 'local' ? path || m.root_path : '',
              folder_id: m.medium === 'gdrive' ? folderId || '' : '',
            },
            { signal }
          ),
        {
          onSuccess: (res) => {
            setListing(res);
          },
          onError: (e) => {
            setErr(getErrorMessage(e, '加载目标目录失败'));
          },
        }
      );
    },
    [run]
  );

  const activeMediumId = activeMedium?.id;
  const activeMediumRef = useRef(activeMedium);
  activeMediumRef.current = activeMedium;

  useEffect(() => {
    const medium = activeMediumRef.current;
    if (activeMediumId && medium && medium.id === activeMediumId) {
      void loadDir(medium);
    } else {
      cancel();
      setListing(null);
    }
  }, [activeMediumId, cancel, loadDir]);

  const listingMatchesMedium = isListingForMedium(activeMedium, listing);
  const sortedDirs = useMemo(
    () =>
      (listing?.entries || [])
        .filter((e) => e.is_dir)
        .sort((a, b) => FILE_NAME_COLLATOR.compare(a.name, b.name)),
    [listing]
  );
  const dirs = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return sortedDirs;
    return sortedDirs.filter((d) => d.name.toLowerCase().includes(q));
  }, [sortedDirs, searchQuery]);

  const handleMediumChange = (nextMediumId: string) => {
    setListing(null);
    setErr('');
    setSearchQuery('');
    setSelectedMediumId(nextMediumId);
  };

  const handleNavigate = (path: string, folderId: string) => {
    setSearchQuery('');
    if (activeMedium) {
      void loadDir(activeMedium, path, folderId);
    }
  };

  const handleConfirm = async (migration?: FmMoveMigrationOpts) => {
    if (!activeMedium || !listing || loading || !listingMatchesMedium) return;
    setSubmitting(true);
    try {
      await onConfirm({
        medium: activeMedium.medium,
        drive_id: activeMedium.drive_id,
        path: listing.current_path,
        folder_id: listing.current_id,
        ...(migration ? { migration } : {}),
      });
      onClose();
    } finally {
      setSubmitting(false);
    }
  };

  return {
    selectedMediumId,
    activeMedium,
    listing,
    loading,
    submitting,
    err,
    listingMatchesMedium,
    searchQuery,
    setSearchQuery,
    totalDirCount: sortedDirs.length,
    dirs,
    handleMediumChange,
    handleNavigate,
    handleConfirm,
  };
}
