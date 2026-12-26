import { useCallback, useEffect, useRef, useState } from 'react';
import { notify } from '../../../stores/toastStore';
import {
  parseHealthzBootId,
  RESTART_POLL_INTERVAL_MS,
  RESTART_POLL_MAX_ATTEMPTS,
} from '../systemUpdateHelpers';

export function useRestartPolling() {
  const [restarting, setRestarting] = useState(false);

  const pollTimerRef = useRef<number | null>(null);
  const pollAbortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);

  const stopRestartPolling = useCallback(() => {
    if (pollTimerRef.current !== null) {
      window.clearTimeout(pollTimerRef.current);
      pollTimerRef.current = null;
    }
    if (pollAbortRef.current) {
      pollAbortRef.current.abort();
      pollAbortRef.current = null;
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      stopRestartPolling();
      setRestarting(false);
    };
  }, [stopRestartPolling]);

  const startRestartPolling = useCallback(
    (initialBootId: string | null) => {
      if (!mountedRef.current) return;
      stopRestartPolling();
      setRestarting(true);
      let attempts = 0;
      let sawOffline = false;
      let baselineBootId = initialBootId?.trim() || null;

      const pollOnce = async () => {
        pollTimerRef.current = null;
        if (!mountedRef.current) return;
        attempts += 1;
        const ctrl = new AbortController();
        pollAbortRef.current = ctrl;
        try {
          const resp = await fetch('/healthz', { cache: 'no-store', signal: ctrl.signal });
          if (!mountedRef.current || ctrl.signal.aborted) return;
          if (!resp.ok) {
            sawOffline = true;
          } else {
            let bootId: string | null = null;
            try {
              bootId = parseHealthzBootId(await resp.json());
            } catch {
              // Fall back to /readyz check after an offline transition if /healthz is non-JSON.
            }
            if (!mountedRef.current || ctrl.signal.aborted) return;

            if (baselineBootId && bootId) {
              if (bootId !== baselineBootId) {
                stopRestartPolling();
                window.location.reload();
                return;
              }
            } else if (!baselineBootId && !sawOffline && bootId) {
              baselineBootId = bootId;
            } else if (sawOffline) {
              const readyResp = await fetch('/readyz', {
                cache: 'no-store',
                signal: ctrl.signal,
              });
              if (!mountedRef.current || ctrl.signal.aborted) return;
              if (readyResp.ok) {
                stopRestartPolling();
                window.location.reload();
                return;
              }
            }
          }
        } catch {
          if (!mountedRef.current || ctrl.signal.aborted) return;
          sawOffline = true;
        } finally {
          if (pollAbortRef.current === ctrl) {
            pollAbortRef.current = null;
          }
        }

        if (!mountedRef.current) return;
        if (attempts >= RESTART_POLL_MAX_ATTEMPTS) {
          stopRestartPolling();
          setRestarting(false);
          notify('info', '等待重启超时，请手动刷新页面确认新版本状态');
          return;
        }
        pollTimerRef.current = window.setTimeout(() => {
          void pollOnce();
        }, RESTART_POLL_INTERVAL_MS);
      };

      pollTimerRef.current = window.setTimeout(() => {
        void pollOnce();
      }, RESTART_POLL_INTERVAL_MS);
    },
    [stopRestartPolling]
  );

  return {
    restarting,
    startRestartPolling,
    stopRestartPolling,
  };
}
