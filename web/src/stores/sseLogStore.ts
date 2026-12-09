import { useSyncExternalStore } from 'react';
import type { RealtimeLogEvent } from '../types';

const MAX_LOG_ENTRIES = 500;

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

let logsSnapshot: DisplayLogEvent[] = [];
let arrivalCountSnapshot = 0;
let connectedSnapshot = false;
let activeEventSource: EventSource | null = null;
let activeUrl: string | null = null;
let pendingLogs: DisplayLogEvent[] = [];
let pendingRafId: number | null = null;

const logListeners = new Set<() => void>();
const connectedListeners = new Set<() => void>();

function notifyLogListeners() {
  for (const listener of logListeners) {
    listener();
  }
}

function notifyConnectedListeners() {
  for (const listener of connectedListeners) {
    listener();
  }
}

function setConnected(next: boolean) {
  if (connectedSnapshot === next) return;
  connectedSnapshot = next;
  notifyConnectedListeners();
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
  arrivalCountSnapshot += batch.length;
  const combined = logsSnapshot.concat(batch);
  logsSnapshot =
    combined.length > MAX_LOG_ENTRIES
      ? combined.slice(-MAX_LOG_ENTRIES)
      : combined;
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

export function seedSseLogs(initialLogs: RealtimeLogEvent[]) {
  if (logsSnapshot.length > 0 || pendingLogs.length > 0 || initialLogs.length === 0) return;
  logsSnapshot = initialLogs.slice(-MAX_LOG_ENTRIES).map(toDisplayLogEvent);
  notifyLogListeners();
}

export function clearSseLogs() {
  const hadPending = pendingLogs.length > 0 || pendingRafId !== null;
  cancelPendingFlush();
  if (logsSnapshot.length === 0 && !hadPending) return;
  logsSnapshot = [];
  notifyLogListeners();
}

export function syncSseConnection(enabled: boolean) {
  if (!enabled) {
    cancelPendingFlush();
    if (activeEventSource) {
      activeEventSource.close();
      activeEventSource = null;
      activeUrl = null;
    }
    setConnected(false);
    return;
  }

  const url = '/api/events';

  if (
    activeEventSource &&
    activeUrl === url &&
    activeEventSource.readyState !== EventSource.CLOSED
  ) {
    return;
  }

  if (activeEventSource) {
    activeEventSource.close();
    activeEventSource = null;
  }

  activeUrl = url;
  const es = new EventSource(url);
  activeEventSource = es;
  es.onopen = () => {
    if (activeEventSource !== es) return;
    setConnected(true);
  };
  es.onerror = () => {
    if (activeEventSource !== es) return;
    setConnected(false);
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

function subscribeConnected(listener: () => void) {
  connectedListeners.add(listener);
  return () => {
    connectedListeners.delete(listener);
  };
}

function getConnectedSnapshot(): boolean {
  return connectedSnapshot;
}

export function useSseLogs(): DisplayLogEvent[] {
  return useSyncExternalStore(subscribeLogs, getLogsSnapshot, getLogsSnapshot);
}

export function useSseLogArrivalCount(): number {
  return useSyncExternalStore(
    subscribeLogs,
    getArrivalCountSnapshot,
    getArrivalCountSnapshot
  );
}

export function useSseConnected(): boolean {
  return useSyncExternalStore(
    subscribeConnected,
    getConnectedSnapshot,
    getConnectedSnapshot
  );
}
