import { useCallback, useEffect, useRef } from 'react';

export interface UseVisibilityPollingOptions {
  enabled?: boolean;
  intervalMs: number | (() => number);
  immediate?: boolean;
  onPoll: (signal: AbortSignal) => void | Promise<void>;
}

function isDocumentVisible(): boolean {
  return typeof document === 'undefined' || document.visibilityState !== 'hidden';
}

export function useVisibilityPolling({
  enabled = true,
  intervalMs,
  immediate = false,
  onPoll,
}: UseVisibilityPollingOptions): {
  trigger: () => void;
  abort: () => void;
} {
  const enabledRef = useRef(enabled);
  enabledRef.current = enabled;

  const intervalMsRef = useRef(intervalMs);
  intervalMsRef.current = intervalMs;

  const onPollRef = useRef(onPoll);
  onPollRef.current = onPoll;

  const mountedRef = useRef(false);
  const timerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const abortControllerRef = useRef<AbortController | null>(null);
  const prevVisibleRef = useRef<boolean>(isDocumentVisible());

  const clearTimer = useCallback(() => {
    if (timerRef.current !== null) {
      clearTimeout(timerRef.current);
      timerRef.current = null;
    }
  }, []);

  const abort = useCallback(() => {
    if (abortControllerRef.current) {
      abortControllerRef.current.abort();
      abortControllerRef.current = null;
    }
  }, []);

  const scheduleNextRef = useRef<() => void>(() => {});

  const runPoll = useCallback(() => {
    if (!mountedRef.current || !enabledRef.current || !isDocumentVisible()) {
      return;
    }
    clearTimer();
    abort();

    const ctrl = new AbortController();
    abortControllerRef.current = ctrl;

    const finish = () => {
      if (abortControllerRef.current === ctrl) {
        abortControllerRef.current = null;
      }
      if (mountedRef.current && enabledRef.current && isDocumentVisible() && !ctrl.signal.aborted) {
        scheduleNextRef.current();
      }
    };

    try {
      const result = onPollRef.current(ctrl.signal);
      if (result && typeof result.then === 'function') {
        void Promise.resolve(result)
          .catch(() => {})
          .finally(finish);
      } else {
        finish();
      }
    } catch {
      finish();
    }
  }, [abort, clearTimer]);

  const scheduleNext = useCallback(() => {
    clearTimer();
    if (!mountedRef.current || !enabledRef.current || !isDocumentVisible()) {
      return;
    }
    let rawInterval: number;
    try {
      rawInterval =
        typeof intervalMsRef.current === 'function'
          ? intervalMsRef.current()
          : intervalMsRef.current;
    } catch {
      return;
    }
    if (!Number.isFinite(rawInterval)) {
      return;
    }
    const delay = Math.max(0, rawInterval);
    timerRef.current = setTimeout(() => {
      timerRef.current = null;
      runPoll();
    }, delay);
  }, [clearTimer, runPoll]);

  scheduleNextRef.current = scheduleNext;

  useEffect(() => {
    mountedRef.current = true;
    prevVisibleRef.current = isDocumentVisible();

    if (enabled && isDocumentVisible()) {
      if (immediate) {
        runPoll();
      } else {
        scheduleNext();
      }
    } else {
      clearTimer();
      abort();
    }

    const handleVisibilityChange = () => {
      const nowVisible = isDocumentVisible();
      const wasVisible = prevVisibleRef.current;
      prevVisibleRef.current = nowVisible;

      if (!nowVisible) {
        clearTimer();
        abort();
      } else if (!wasVisible && enabledRef.current) {
        runPoll();
      }
    };

    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', handleVisibilityChange);
    }
    return () => {
      mountedRef.current = false;
      if (typeof document !== 'undefined') {
        document.removeEventListener('visibilitychange', handleVisibilityChange);
      }
      clearTimer();
      abort();
    };
  }, [enabled, immediate, runPoll, scheduleNext, clearTimer, abort]);

  return {
    trigger: runPoll,
    abort,
  };
}
