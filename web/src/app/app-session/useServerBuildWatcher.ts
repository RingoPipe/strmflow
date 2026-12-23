import { useCallback, useEffect, useRef, useState } from 'react';
import { reloadForServerBuild, subscribeServerBuildChange } from '../../api/client';

export function useServerBuildWatcher(hasUnsavedChanges: boolean) {
  const [pendingServerBuild, setPendingServerBuild] = useState<string | null>(null);
  const hasUnsavedChangesRef = useRef(hasUnsavedChanges);
  hasUnsavedChangesRef.current = hasUnsavedChanges;
  const autoReloadTriggeredRef = useRef(false);

  useEffect(() => {
    return subscribeServerBuildChange((nextBuild) => {
      if (hasUnsavedChangesRef.current) {
        setPendingServerBuild(nextBuild);
        return;
      }
      if (autoReloadTriggeredRef.current) return;
      autoReloadTriggeredRef.current = true;
      reloadForServerBuild();
    });
  }, []);

  const clearPendingServerBuild = useCallback(() => {
    setPendingServerBuild(null);
  }, []);

  return {
    pendingServerBuild,
    clearPendingServerBuild,
  };
}
