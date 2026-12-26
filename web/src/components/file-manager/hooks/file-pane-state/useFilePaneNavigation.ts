import { useCallback, useState } from 'react';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../../types/filemanager';

export interface UseFilePaneNavigationParams {
  activeMedium: FmStorageMedium | null;
  listing: FmListResp | null;
  loadDirectory: (
    m: FmStorageMedium,
    opts?: { path?: string; folderId?: string; live?: boolean }
  ) => Promise<boolean>;
  setPreviewTarget: (entry: FmEntry | null) => void;
}

export function useFilePaneNavigation({
  activeMedium,
  listing,
  loadDirectory,
  setPreviewTarget,
}: UseFilePaneNavigationParams) {
  const [editingPath, setEditingPath] = useState(false);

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
    [activeMedium, loadDirectory, setPreviewTarget]
  );

  const handleGoParent = useCallback(() => {
    if (!activeMedium || !listing || listing.breadcrumbs.length <= 1) return;
    const parent = listing.breadcrumbs[listing.breadcrumbs.length - 2];
    void loadDirectory(activeMedium, {
      path: parent.path,
      folderId: parent.id,
    });
  }, [activeMedium, listing, loadDirectory]);

  return {
    editingPath,
    setEditingPath,
    handleOpenEntry,
    handleGoParent,
  };
}
