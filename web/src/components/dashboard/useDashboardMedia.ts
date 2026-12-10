import { useCallback, useState } from 'react';
import type { DashboardMediaResp } from '../../types';
import { authApi } from '../../api/auth';
import { isAbortError, isUnauthorizedError } from '../../api/client';
import { useVisibilityPolling } from '../../hooks/useVisibilityPolling';

export function useDashboardMedia() {
  const [mediaData, setMediaData] = useState<DashboardMediaResp | null>(null);
  const [loadingMedia, setLoadingMedia] = useState(true);

  const loadMedia = useCallback(async (signal: AbortSignal) => {
    try {
      setLoadingMedia(true);
      const data = await authApi.getDashboardMedia({ signal });
      if (!signal.aborted) {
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

  const { trigger: triggerMediaPoll } = useVisibilityPolling({
    intervalMs: 30000,
    immediate: true,
    onPoll: loadMedia,
  });

  return {
    mediaData,
    loadingMedia,
    triggerMediaPoll,
  };
}
