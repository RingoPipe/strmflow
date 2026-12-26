import { logsApi } from '../../api/logs';
import type { RealtimeLogEvent } from '../../types/logs';
import {
  appendLog,
  cancelPendingFlush,
  clearLogsState,
  mergeBackfilledLogs,
  setStatus,
} from './state';
import { BASE_RECONNECT_DELAY_MS, MAX_RECONNECT_DELAY_MS, SSE_EVENTS_URL } from './types';

let connectionEnabled = false;
let hasConnectedOnce = false;
let retryAttempt = 0;
let reconnectTimerId: ReturnType<typeof setTimeout> | null = null;
let backfillAbortController: AbortController | null = null;
let activeEventSource: EventSource | null = null;
let activeUrl: string | null = null;

function clearReconnectTimer() {
  if (reconnectTimerId !== null) {
    clearTimeout(reconnectTimerId);
    reconnectTimerId = null;
  }
}

function abortBackfill() {
  if (backfillAbortController) {
    backfillAbortController.abort();
    backfillAbortController = null;
  }
}

async function backfillMissedLogs() {
  abortBackfill();
  const controller = new AbortController();
  backfillAbortController = controller;
  try {
    const entries = await logsApi.getLogs({ signal: controller.signal });
    if (controller.signal.aborted || !connectionEnabled || backfillAbortController !== controller) {
      return;
    }
    if (Array.isArray(entries)) {
      mergeBackfilledLogs(entries);
    }
  } catch {
    // Ignore transient backfill errors; live SSE stream remains active
  } finally {
    if (backfillAbortController === controller) {
      backfillAbortController = null;
    }
  }
}

function computeReconnectDelayMs(attempt: number): number {
  const base = Math.min(MAX_RECONNECT_DELAY_MS, BASE_RECONNECT_DELAY_MS * 2 ** attempt);
  const jitter = Math.round(Math.min(1000, base * 0.25) * Math.random());
  return Math.min(MAX_RECONNECT_DELAY_MS, base + jitter);
}

function scheduleReconnect() {
  if (!connectionEnabled || reconnectTimerId !== null) return;
  const delay = computeReconnectDelayMs(retryAttempt);
  retryAttempt += 1;
  reconnectTimerId = setTimeout(() => {
    reconnectTimerId = null;
    if (!connectionEnabled) return;
    openEventSource();
  }, delay);
}

function closeEventSource(es: EventSource) {
  es.onopen = null;
  es.onerror = null;
  es.onmessage = null;
  es.close();
}

function openEventSource() {
  if (activeEventSource) {
    closeEventSource(activeEventSource);
    activeEventSource = null;
  }

  activeUrl = SSE_EVENTS_URL;
  setStatus('reconnecting');
  const es = new EventSource(SSE_EVENTS_URL);
  activeEventSource = es;

  es.onopen = () => {
    if (activeEventSource !== es) return;
    const shouldBackfill = hasConnectedOnce;
    hasConnectedOnce = true;
    retryAttempt = 0;
    clearReconnectTimer();
    setStatus('connected');
    if (shouldBackfill) {
      void backfillMissedLogs();
    }
  };

  es.onerror = () => {
    if (activeEventSource !== es) return;
    if (es.readyState === EventSource.CLOSED) {
      closeEventSource(es);
      activeEventSource = null;
      activeUrl = null;
      setStatus('disconnected');
      scheduleReconnect();
      return;
    }
    setStatus('reconnecting');
  };

  es.onmessage = (ev) => {
    if (activeEventSource !== es) return;
    try {
      const parsed = JSON.parse(ev.data) as RealtimeLogEvent;
      appendLog(parsed);
    } catch {
      // heartbeat
    }
  };
}

export function clearSseLogs() {
  abortBackfill();
  clearLogsState();
}

export function syncSseConnection(enabled: boolean) {
  if (!enabled) {
    connectionEnabled = false;
    hasConnectedOnce = false;
    retryAttempt = 0;
    clearReconnectTimer();
    abortBackfill();
    cancelPendingFlush();
    if (activeEventSource) {
      closeEventSource(activeEventSource);
      activeEventSource = null;
      activeUrl = null;
    }
    setStatus('disconnected');
    return;
  }

  connectionEnabled = true;

  if (
    activeEventSource &&
    activeUrl === SSE_EVENTS_URL &&
    activeEventSource.readyState !== EventSource.CLOSED
  ) {
    return;
  }

  clearReconnectTimer();
  openEventSource();
}

export function reconnectSse() {
  connectionEnabled = true;
  clearReconnectTimer();
  abortBackfill();
  retryAttempt = 0;
  openEventSource();
}
