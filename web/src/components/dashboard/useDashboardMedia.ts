import { useCallback, useRef, useState } from 'react';
import type { DashboardMediaResp } from '../../types/dashboard';
import { authApi } from '../../api/auth';
import { isAbortError, isUnauthorizedError } from '../../api/client';
import { useVisibilityPolling } from '../../hooks/useVisibilityPolling';
import { registerSessionResetHandler } from '../../stores/sessionResetRegistry';

let cachedDashboardMedia: DashboardMediaResp | null = null;

export function resetDashboardMediaCache() {
  cachedDashboardMedia = null;
}

registerSessionResetHandler(resetDashboardMediaCache);

export function useDashboardMedia() {
  const [mediaData, setMediaData] = useState<DashboardMediaResp | null>(() => cachedDashboardMedia);
  const [loadingMedia, setLoadingMedia] = useState(() => cachedDashboardMedia === null);
  const forceNextRef = useRef(false);

  const loadMedia = useCallback(async (signal: AbortSignal) => {
    const force = forceNextRef.current;
    forceNextRef.current = false;
    try {
      if (cachedDashboardMedia === null || force) {
        setLoadingMedia(true);
      }
      const data = await authApi.getDashboardMedia(force ? { signal, force: true } : { signal });
      if (!signal.aborted) {
        cachedDashboardMedia = data;
        setMediaData(data);
      }
    } catch (e: unknown) {
      if (isAbortError(e) || isUnauthorizedError(e)) return;
      // keep previous snapshot on transient failure
    } finally {
      if (!signal.aborted) {
        setLoadingMedia(false);
      }
    }
  }, []);

  const { trigger } = useVisibilityPolling({
    intervalMs: 30000,
    immediate: true,
    onPoll: loadMedia,
  });

  const triggerMediaPoll = useCallback(
    (force = false) => {
      if (force) {
        forceNextRef.current = true;
      }
      trigger();
    },
    [trigger]
  );

  return {
    mediaData,
    loadingMedia,
    triggerMediaPoll,
  };
}
