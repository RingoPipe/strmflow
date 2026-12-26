import { useSyncExternalStore } from 'react';
import {
  getConnectedSnapshot,
  getLogsSnapshot,
  getSseLogArrivalCount,
  getStatusSnapshot,
  subscribeLogs,
  subscribeStatus,
} from './sse-log/state';
import type { DisplayLogEvent, SseConnectionStatus } from './sse-log/types';

export type { DisplayLogEvent, SseConnectionStatus } from './sse-log/types';
export { formatLogTimestamp } from './sse-log/logBuffer';
export { getSseLogArrivalCount, seedSseLogs } from './sse-log/state';
export { clearSseLogs, reconnectSse, syncSseConnection } from './sse-log/connection';

export function useSseLogs(): DisplayLogEvent[] {
  return useSyncExternalStore(subscribeLogs, getLogsSnapshot, getLogsSnapshot);
}

export function useSseLogArrivalCount(): number {
  return useSyncExternalStore(subscribeLogs, getSseLogArrivalCount, getSseLogArrivalCount);
}

export function useSseStatus(): SseConnectionStatus {
  return useSyncExternalStore(subscribeStatus, getStatusSnapshot, getStatusSnapshot);
}

export function useSseConnected(): boolean {
  return useSyncExternalStore(subscribeStatus, getConnectedSnapshot, getConnectedSnapshot);
}
