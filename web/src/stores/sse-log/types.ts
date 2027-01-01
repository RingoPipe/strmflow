import type { RealtimeLogEvent } from '../../types/logs';

export const MAX_LOG_ENTRIES = 2000;
export const BASE_RECONNECT_DELAY_MS = 1000;
export const MAX_RECONNECT_DELAY_MS = 30000;
export const SSE_EVENTS_URL = '/api/events';

export type SseConnectionStatus = 'connected' | 'reconnecting' | 'disconnected';

export interface DisplayLogEvent extends RealtimeLogEvent {
  formattedTime: string;
}

export interface LogMergeResult {
  nextLogs: DisplayLogEvent[];
  addedCount: number;
}
