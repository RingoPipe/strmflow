import { useSyncExternalStore } from 'react';
import { getStoredToken } from '../api';
import type { RealtimeLogEvent } from '../types';

const MAX_LOG_ENTRIES = 500;

let logsSnapshot: RealtimeLogEvent[] = [];
let connectedSnapshot = false;
let activeEventSource: EventSource | null = null;
let activeUrl: string | null = null;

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

function appendLog(entry: RealtimeLogEvent) {
  logsSnapshot = [...logsSnapshot.slice(-(MAX_LOG_ENTRIES - 1)), entry];
  notifyLogListeners();
}

export function seedSseLogs(initialLogs: RealtimeLogEvent[]) {
  if (logsSnapshot.length > 0 || initialLogs.length === 0) return;
  logsSnapshot = initialLogs.slice(-MAX_LOG_ENTRIES);
  notifyLogListeners();
}

export function clearSseLogs() {
  if (logsSnapshot.length === 0) return;
  logsSnapshot = [];
  notifyLogListeners();
}

export function syncSseConnection(enabled: boolean) {
  if (!enabled) {
    if (activeEventSource) {
      activeEventSource.close();
      activeEventSource = null;
      activeUrl = null;
    }
    setConnected(false);
    return;
  }

  const token = getStoredToken();
  const url = token ? `/api/events?token=${encodeURIComponent(token)}` : '/api/events';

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

function getLogsSnapshot(): RealtimeLogEvent[] {
  return logsSnapshot;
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

export function useSseLogs(): RealtimeLogEvent[] {
  return useSyncExternalStore(subscribeLogs, getLogsSnapshot, getLogsSnapshot);
}

export function useSseConnected(): boolean {
  return useSyncExternalStore(
    subscribeConnected,
    getConnectedSnapshot,
    getConnectedSnapshot
  );
}
