import { useEffect, useMemo, useState } from 'react';
import type { FmStorageMedium } from '../../../types/filemanager';
import { groupMediaByKind } from './filePaneEntries';

export function useFilePaneMedium(media: FmStorageMedium[], initialMediumId: string) {
  const [selectedMediumId, setSelectedMediumId] = useState(initialMediumId);

  const activeMedium = useMemo(
    () => media.find((m) => m.id === selectedMediumId) || media[0] || null,
    [media, selectedMediumId]
  );

  useEffect(() => {
    if (!selectedMediumId && media.length > 0) {
      setSelectedMediumId(initialMediumId || media[0].id);
    } else if (
      selectedMediumId &&
      media.length > 0 &&
      !media.some((m) => m.id === selectedMediumId)
    ) {
      setSelectedMediumId(media[0].id);
    }
  }, [media, selectedMediumId, initialMediumId]);

  const { localMedia, mountMedia, gdriveMedia } = useMemo(() => groupMediaByKind(media), [media]);

  return {
    selectedMediumId,
    setSelectedMediumId,
    activeMedium,
    localMedia,
    mountMedia,
    gdriveMedia,
  };
}
