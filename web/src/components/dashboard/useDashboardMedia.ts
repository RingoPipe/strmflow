import { useCallback, useEffect, useRef, useState } from 'react';
import type { DashboardMediaResp } from '../../types/dashboard';
import { authApi } from '../../api/auth';
import { isAbortError, isUnauthorizedError } from '../../api/client';
import { useVisibilityPolling } from '../../hooks/useVisibilityPolling';
import { registerSessionResetHandler } from '../../stores/sessionResetRegistry';

let cachedDashboardMedia: DashboardMediaResp | null = null;
let cacheEpoch = 0;

export function resetDashboardMediaCache() {
  cachedDashboardMedia = null;
  cacheEpoch += 1;
}

registerSessionResetHandler(resetDashboardMediaCache);

export function useDashboardMedia() {
  const [mediaData, setMediaData] = useState<DashboardMediaResp | null>(() => cachedDashboardMedia);
  const [loadingMedia, setLoadingMedia] = useState(() => cachedDashboardMedia === null);
  const [mediaError, setMediaError] = useState<string | null>(null);
  const forceNextRef = useRef(false);
  const requestSeqRef = useRef(0);
  const mountedRef = useRef(true);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      forceNextRef.current = false;
    };
  }, []);

  const loadMedia = useCallback(async (signal: AbortSignal) => {
    if (!mountedRef.current || signal.aborted) return;
    const force = forceNextRef.current;
    forceNextRef.current = false;
    const seq = ++requestSeqRef.current;
    const epoch = cacheEpoch;
    const isCurrent = () =>
      mountedRef.current &&
      !signal.aborted &&
      requestSeqRef.current === seq &&
      cacheEpoch === epoch;

    try {
      if (cachedDashboardMedia === null || force) {
        setLoadingMedia(true);
      }
      const data = await authApi.getDashboardMedia(force ? { signal, force: true } : { signal });
      if (isCurrent()) {
        if (!data || typeof data !== 'object') {
          setMediaError('媒体数据格式异常');
          return;
        }
        cachedDashboardMedia = data;
        setMediaData(data);
        setMediaError(null);
      }
    } catch (e: unknown) {
      if (isAbortError(e) || isUnauthorizedError(e)) return;
      if (isCurrent()) {
        setMediaError(e instanceof Error && e.message ? e.message : '加载媒体数据失败');
      }
    } finally {
      if (mountedRef.current && !signal.aborted && requestSeqRef.current === seq) {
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
      if (!mountedRef.current) return;
      if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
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
    mediaError,
    triggerMediaPoll,
  };
}
