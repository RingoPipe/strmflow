import { useCallback, useEffect, useRef, useState } from 'react';
import { reloadForServerBuild, subscribeServerBuildChange } from '../../api/client';

export function useServerBuildWatcher(hasUnsavedChanges: boolean) {
  const [pendingServerBuild, setPendingServerBuild] = useState<string | null>(null);
  const hasUnsavedChangesRef = useRef(hasUnsavedChanges);
  hasUnsavedChangesRef.current = hasUnsavedChanges;
  const autoReloadTriggeredRef = useRef(false);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    const unsubscribe = subscribeServerBuildChange((nextBuild) => {
      const normalizedBuild = nextBuild?.trim();
      if (!normalizedBuild || !mountedRef.current) return;
      if (hasUnsavedChangesRef.current) {
        setPendingServerBuild(normalizedBuild);
        return;
      }
      if (autoReloadTriggeredRef.current) return;
      autoReloadTriggeredRef.current = true;
      reloadForServerBuild();
    });
    return () => {
      mountedRef.current = false;
      unsubscribe();
    };
  }, []);

  const clearPendingServerBuild = useCallback(() => {
    setPendingServerBuild(null);
  }, []);

  return {
    pendingServerBuild,
    clearPendingServerBuild,
  };
}
