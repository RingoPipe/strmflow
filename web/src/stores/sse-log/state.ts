import type { RealtimeLogEvent } from '../../types/logs';
import {
  mergeBackfillEntries,
  mergePendingLogs,
  seedInitialLogs,
  toDisplayLogEvent,
} from './logBuffer';
import { MAX_LOG_ENTRIES, type DisplayLogEvent, type SseConnectionStatus } from './types';

const MAX_PENDING_LOGS = MAX_LOG_ENTRIES * 2;

let logsSnapshot: DisplayLogEvent[] = [];
let arrivalCountSnapshot = 0;
let statusSnapshot: SseConnectionStatus = 'disconnected';
let pendingLogs: DisplayLogEvent[] = [];
let droppedPendingCount = 0;
let pendingRafId: number | null = null;

const logListeners = new Set<() => void>();
const statusListeners = new Set<() => void>();

function notifyLogListeners() {
  for (const listener of Array.from(logListeners)) {
    listener();
  }
}

function notifyStatusListeners() {
  for (const listener of Array.from(statusListeners)) {
    listener();
  }
}

export function setStatus(next: SseConnectionStatus) {
  if (statusSnapshot === next) return;
  statusSnapshot = next;
  notifyStatusListeners();
}

export function cancelPendingFlush() {
  if (pendingRafId !== null) {
    if (typeof cancelAnimationFrame === 'function') {
      cancelAnimationFrame(pendingRafId);
    }
    pendingRafId = null;
  }
  pendingLogs = [];
  droppedPendingCount = 0;
}

function flushPendingLogs() {
  pendingRafId = null;
  if (pendingLogs.length === 0 && droppedPendingCount === 0) return;
  const batch = pendingLogs;
  const dropped = droppedPendingCount;
  pendingLogs = [];
  droppedPendingCount = 0;

  const merged = mergePendingLogs(logsSnapshot, batch);
  if (!merged && dropped === 0) return;

  arrivalCountSnapshot += dropped + (merged?.addedCount ?? 0);
  if (merged) {
    logsSnapshot = merged.nextLogs;
  }
  notifyLogListeners();
}

export function appendLog(entry: RealtimeLogEvent) {
  pendingLogs.push(toDisplayLogEvent(entry));
  if (pendingLogs.length > MAX_PENDING_LOGS) {
    const overflow = pendingLogs.length - MAX_LOG_ENTRIES;
    pendingLogs = pendingLogs.slice(overflow);
    droppedPendingCount += overflow;
  }
  if (typeof requestAnimationFrame !== 'function') {
    flushPendingLogs();
    return;
  }
  if (pendingRafId === null) {
    pendingRafId = requestAnimationFrame(flushPendingLogs);
  }
}

export function mergeBackfilledLogs(entries: RealtimeLogEvent[]) {
  const merged = mergeBackfillEntries(logsSnapshot, pendingLogs, entries);
  if (!merged) return;

  arrivalCountSnapshot += merged.addedCount;
  logsSnapshot = merged.nextLogs;
  notifyLogListeners();
}

export function seedSseLogs(initialLogs: RealtimeLogEvent[]) {
  if (logsSnapshot.length > 0 || pendingLogs.length > 0 || initialLogs.length === 0) return;
  logsSnapshot = seedInitialLogs(initialLogs);
  notifyLogListeners();
}

export function clearLogsState() {
  const hadPending = pendingLogs.length > 0 || pendingRafId !== null;
  cancelPendingFlush();
  if (logsSnapshot.length === 0 && !hadPending) return;
  logsSnapshot = [];
  notifyLogListeners();
}

export function subscribeLogs(listener: () => void) {
  logListeners.add(listener);
  return () => {
    logListeners.delete(listener);
  };
}

export function getLogsSnapshot(): DisplayLogEvent[] {
  return logsSnapshot;
}

export function getSseLogArrivalCount(): number {
  return arrivalCountSnapshot;
}

export function subscribeStatus(listener: () => void) {
  statusListeners.add(listener);
  return () => {
    statusListeners.delete(listener);
  };
}

export function getStatusSnapshot(): SseConnectionStatus {
  return statusSnapshot;
}

export function getConnectedSnapshot(): boolean {
  return statusSnapshot === 'connected';
}
