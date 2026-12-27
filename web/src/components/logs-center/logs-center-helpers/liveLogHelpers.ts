import type { DisplayLogEvent } from '../../../stores/sseLogStore';

export function formatPlainLogLine(log: DisplayLogEvent): string {
  return `${log.formattedTime ?? ''} [${log.level ?? ''}] [${log.scope ?? ''}] ${log.message ?? ''}`;
}

export function logLevelBadgeClass(level: string): string {
  switch ((level ?? '').toUpperCase()) {
    case 'ERROR':
      return 'bg-rose-500/10 text-rose-700 dark:bg-rose-400/15 dark:text-rose-300';
    case 'WARN':
    case 'WARNING':
      return 'bg-amber-500/15 text-amber-800 dark:bg-amber-400/15 dark:text-amber-300';
    case 'SUCCESS':
      return 'bg-emerald-500/10 text-emerald-700 dark:bg-emerald-400/15 dark:text-emerald-300';
    case 'DEBUG':
      return 'bg-slate-500/10 text-slate-600 dark:bg-zinc-400/15 dark:text-zinc-300';
    case 'TRACE':
      return 'bg-slate-400/10 text-slate-600 dark:bg-zinc-500/15 dark:text-zinc-300';
    default:
      return 'bg-teal-500/10 text-teal-700 dark:bg-teal-400/15 dark:text-teal-300';
  }
}

export function buildLogExportFilename(now: Date = new Date()): string {
  const safeNow = now instanceof Date && !Number.isNaN(now.getTime()) ? now : new Date();
  const pad = (n: number) => String(n).padStart(2, '0');
  const stamp = `${safeNow.getFullYear()}${pad(safeNow.getMonth() + 1)}${pad(safeNow.getDate())}-${pad(
    safeNow.getHours()
  )}${pad(safeNow.getMinutes())}${pad(safeNow.getSeconds())}`;
  return `strmflow-logs-${stamp}.log`;
}

export interface LogScopeOption {
  scope: string;
  count: number;
}

export function collectActiveLogScopes(logs: DisplayLogEvent[]): LogScopeOption[] {
  const counts = new Map<string, number>();
  for (const log of logs) {
    const key = (log.scope ?? '').trim();
    if (!key) continue;
    counts.set(key, (counts.get(key) ?? 0) + 1);
  }
  return Array.from(counts.entries())
    .map(([scope, count]) => ({ scope, count }))
    .sort((a, b) => b.count - a.count || a.scope.localeCompare(b.scope));
}

export function filterLiveLogs(
  logs: DisplayLogEvent[],
  level: string,
  keyword: string,
  newestFirst: boolean,
  scope: string = 'ALL'
): DisplayLogEvent[] {
  const targetLevel = (level || 'ALL').toUpperCase();
  const q = (keyword ?? '').trim().toLowerCase();
  const normalizedScope = (scope ?? 'ALL').trim();
  const arr = logs.filter((l) => {
    const normalized = (l.level ?? '').toUpperCase();
    if (targetLevel !== 'ALL') {
      if (targetLevel === 'WARN') {
        if (normalized !== 'WARN' && normalized !== 'WARNING') return false;
      } else if (normalized !== targetLevel) {
        return false;
      }
    }
    if (normalizedScope && normalizedScope !== 'ALL' && (l.scope ?? '') !== normalizedScope) {
      return false;
    }
    if (
      q &&
      !(l.message ?? '').toLowerCase().includes(q) &&
      !(l.scope ?? '').toLowerCase().includes(q)
    ) {
      return false;
    }
    return true;
  });
  return newestFirst ? [...arr].reverse() : arr;
}
