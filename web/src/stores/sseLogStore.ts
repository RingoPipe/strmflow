import { useSyncExternalStore } from 'react';
import { logsApi } from '../api/logs';
import type { RealtimeLogEvent } from '../types/logs';

const MAX_LOG_ENTRIES = 500;
const BASE_RECONNECT_DELAY_MS = 1000;
const MAX_RECONNECT_DELAY_MS = 30000;
const SSE_EVENTS_URL = '/api/events';

export type SseConnectionStatus = 'connected' | 'reconnecting' | 'disconnected';

export interface DisplayLogEvent extends RealtimeLogEvent {
  formattedTime: string;
}

export function formatLogTimestamp(ts: string): string {
  const d = new Date(ts);
  if (Number.isNaN(d.getTime())) return ts;
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

function toDisplayLogEvent(entry: RealtimeLogEvent): DisplayLogEvent {
  return {
    ...entry,
    formattedTime: formatLogTimestamp(entry.timestamp),
  };
}

function logCompositeKey(
  entry: Pick<RealtimeLogEvent, 'id' | 'timestamp' | 'scope' | 'message'>
): string {
  return `${entry.id}|${entry.timestamp}|${entry.scope}|${entry.message}`;
}

function parseTimestampMs(ts: string): number {
  const ms = Date.parse(ts);
  return Number.isNaN(ms) ? Number.POSITIVE_INFINITY : ms;
}

let logsSnapshot: DisplayLogEvent[] = [];
let arrivalCountSnapshot = 0;
let statusSnapshot: SseConnectionStatus = 'disconnected';
let connectionEnabled = false;
let hasConnectedOnce = false;
let retryAttempt = 0;
let reconnectTimerId: ReturnType<typeof setTimeout> | null = null;
let backfillAbortController: AbortController | null = null;
let activeEventSource: EventSource | null = null;
let activeUrl: string | null = null;
let pendingLogs: DisplayLogEvent[] = [];
let pendingRafId: number | null = null;

const logListeners = new Set<() => void>();
const statusListeners = new Set<() => void>();

function notifyLogListeners() {
  for (const listener of logListeners) {
    listener();
  }
}

function notifyStatusListeners() {
  for (const listener of statusListeners) {
    listener();
  }
}

function setStatus(next: SseConnectionStatus) {
  if (statusSnapshot === next) return;
  statusSnapshot = next;
  notifyStatusListeners();
}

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

function cancelPendingFlush() {
  if (pendingRafId !== null) {
    if (typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(pendingRafId);
    }
    pendingRafId = null;
  }
  pendingLogs = [];
}

function flushPendingLogs() {
  pendingRafId = null;
  if (pendingLogs.length === 0) return;
  const batch = pendingLogs;
  pendingLogs = [];

  const seen = new Set<string>();
  for (const entry of logsSnapshot) {
    seen.add(logCompositeKey(entry));
  }

  const additions: DisplayLogEvent[] = [];
  for (const entry of batch) {
    const key = logCompositeKey(entry);
    if (seen.has(key)) continue;
    seen.add(key);
    additions.push(entry);
  }
  if (additions.length === 0) return;

  arrivalCountSnapshot += additions.length;
  const combined = logsSnapshot.concat(additions);
  logsSnapshot = combined.length > MAX_LOG_ENTRIES ? combined.slice(-MAX_LOG_ENTRIES) : combined;
  notifyLogListeners();
}

function appendLog(entry: RealtimeLogEvent) {
  pendingLogs.push(toDisplayLogEvent(entry));
  if (typeof requestAnimationFrame !== 'function') {
    flushPendingLogs();
    return;
  }
  if (pendingRafId === null) {
    pendingRafId = requestAnimationFrame(flushPendingLogs);
  }
}

function mergeBackfilledLogs(entries: RealtimeLogEvent[]) {
  if (entries.length === 0) return;
  const seen = new Set<string>();
  for (const entry of logsSnapshot) {
    seen.add(logCompositeKey(entry));
  }
  for (const entry of pendingLogs) {
    seen.add(logCompositeKey(entry));
  }

  const additions: DisplayLogEvent[] = [];
  const additionKeys = new Set<string>();
  for (const entry of entries) {
    const key = logCompositeKey(entry);
    if (seen.has(key)) continue;
    seen.add(key);
    additionKeys.add(key);
    additions.push(toDisplayLogEvent(entry));
  }
  if (additions.length === 0) return;

  const combined = logsSnapshot.concat(additions);
  combined.sort((a, b) => {
    const ta = parseTimestampMs(a.timestamp);
    const tb = parseTimestampMs(b.timestamp);
    if (ta !== tb) return ta - tb;
    return a.timestamp.localeCompare(b.timestamp) || a.id - b.id;
  });

  const nextLogs = combined.length > MAX_LOG_ENTRIES ? combined.slice(-MAX_LOG_ENTRIES) : combined;
  let survivingAdditions = 0;
  for (const entry of nextLogs) {
    if (additionKeys.has(logCompositeKey(entry))) {
      survivingAdditions += 1;
    }
  }
  if (survivingAdditions === 0) return;

  arrivalCountSnapshot += survivingAdditions;
  logsSnapshot = nextLogs;
  notifyLogListeners();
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

function openEventSource() {
  if (activeEventSource) {
    activeEventSource.close();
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
      es.close();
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

export function seedSseLogs(initialLogs: RealtimeLogEvent[]) {
  if (logsSnapshot.length > 0 || pendingLogs.length > 0 || initialLogs.length === 0) return;
  logsSnapshot = initialLogs.slice(-MAX_LOG_ENTRIES).map(toDisplayLogEvent);
  notifyLogListeners();
}

export function clearSseLogs() {
  abortBackfill();
  const hadPending = pendingLogs.length > 0 || pendingRafId !== null;
  cancelPendingFlush();
  if (logsSnapshot.length === 0 && !hadPending) return;
  logsSnapshot = [];
  notifyLogListeners();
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
      activeEventSource.close();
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
  retryAttempt = 0;
  openEventSource();
}

function subscribeLogs(listener: () => void) {
  logListeners.add(listener);
  return () => {
    logListeners.delete(listener);
  };
}

function getLogsSnapshot(): DisplayLogEvent[] {
  return logsSnapshot;
}

export function getSseLogArrivalCount(): number {
  return arrivalCountSnapshot;
}

function getArrivalCountSnapshot(): number {
  return arrivalCountSnapshot;
}

function subscribeStatus(listener: () => void) {
  statusListeners.add(listener);
  return () => {
    statusListeners.delete(listener);
  };
}

function getStatusSnapshot(): SseConnectionStatus {
  return statusSnapshot;
}

function getConnectedSnapshot(): boolean {
  return statusSnapshot === 'connected';
}

export function useSseLogs(): DisplayLogEvent[] {
  return useSyncExternalStore(subscribeLogs, getLogsSnapshot, getLogsSnapshot);
}

export function useSseLogArrivalCount(): number {
  return useSyncExternalStore(subscribeLogs, getArrivalCountSnapshot, getArrivalCountSnapshot);
}

export function useSseStatus(): SseConnectionStatus {
  return useSyncExternalStore(subscribeStatus, getStatusSnapshot, getStatusSnapshot);
}

export function useSseConnected(): boolean {
  return useSyncExternalStore(subscribeStatus, getConnectedSnapshot, getConnectedSnapshot);
}
