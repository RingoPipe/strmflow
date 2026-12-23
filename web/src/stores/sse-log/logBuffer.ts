import type { RealtimeLogEvent } from '../../types/logs';
import { MAX_LOG_ENTRIES, type DisplayLogEvent, type LogMergeResult } from './types';

export function formatLogTimestamp(ts: string): string {
  const d = new Date(ts);
  if (Number.isNaN(d.getTime())) return ts;
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function toDisplayLogEvent(entry: RealtimeLogEvent): DisplayLogEvent {
  return {
    ...entry,
    formattedTime: formatLogTimestamp(entry.timestamp),
  };
}

export function logCompositeKey(
  entry: Pick<RealtimeLogEvent, 'id' | 'timestamp' | 'scope' | 'message'>
): string {
  return `${entry.id}|${entry.timestamp}|${entry.scope}|${entry.message}`;
}

function parseTimestampMs(ts: string): number {
  const ms = Date.parse(ts);
  return Number.isNaN(ms) ? Number.POSITIVE_INFINITY : ms;
}

export function seedInitialLogs(initialLogs: RealtimeLogEvent[]): DisplayLogEvent[] {
  return initialLogs.slice(-MAX_LOG_ENTRIES).map(toDisplayLogEvent);
}

export function mergePendingLogs(
  currentLogs: DisplayLogEvent[],
  pendingBatch: DisplayLogEvent[]
): LogMergeResult | null {
  const seen = new Set<string>();
  for (const entry of currentLogs) {
    seen.add(logCompositeKey(entry));
  }

  const additions: DisplayLogEvent[] = [];
  for (const entry of pendingBatch) {
    const key = logCompositeKey(entry);
    if (seen.has(key)) continue;
    seen.add(key);
    additions.push(entry);
  }
  if (additions.length === 0) return null;

  const combined = currentLogs.concat(additions);
  const nextLogs = combined.length > MAX_LOG_ENTRIES ? combined.slice(-MAX_LOG_ENTRIES) : combined;
  return {
    nextLogs,
    addedCount: additions.length,
  };
}

export function mergeBackfillEntries(
  currentLogs: DisplayLogEvent[],
  pendingLogs: DisplayLogEvent[],
  entries: RealtimeLogEvent[]
): LogMergeResult | null {
  if (entries.length === 0) return null;
  const seen = new Set<string>();
  for (const entry of currentLogs) {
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
  if (additions.length === 0) return null;

  const combined = currentLogs.concat(additions);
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
  if (survivingAdditions === 0) return null;

  return {
    nextLogs,
    addedCount: survivingAdditions,
  };
}
