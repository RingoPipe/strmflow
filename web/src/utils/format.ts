import type { ActiveJob } from '../types/common';

interface FormatBytesOptions {
  /** Label returned when bytes <= 0 or falsy. Defaults to `'0 B'`. */
  emptyLabel?: string;
  /**
   * Precision style:
   * - `'compact'` (default): 0 decimals for bytes or values >= 100, else 1 decimal (File Manager style).
   * - `'fixed2'`: 2 decimals for MB and above, 0 decimals for B/KB (Drives style).
   * - `'dashboard'`: 0 decimals for values >= 100, else 1 decimal (Dashboard style).
   */
  style?: 'compact' | 'fixed2' | 'dashboard';
}

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;

export function formatBytes(bytes: number, options?: FormatBytesOptions): string {
  const emptyLabel = options?.emptyLabel ?? '0 B';
  const style = options?.style ?? 'compact';
  if (!bytes || !Number.isFinite(bytes) || bytes <= 0) return emptyLabel;
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < BYTE_UNITS.length - 1) {
    val /= 1024;
    idx++;
  }
  if (style === 'fixed2') {
    return `${val.toFixed(idx >= 2 ? 2 : 0)} ${BYTE_UNITS[idx]}`;
  }
  if (style === 'dashboard') {
    return `${val >= 100 ? val.toFixed(0) : val.toFixed(1)} ${BYTE_UNITS[idx]}`;
  }
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${BYTE_UNITS[idx]}`;
}

export function formatNodeScale(nodes: number): string {
  if (!Number.isFinite(nodes) || nodes <= 0) {
    return '0';
  }
  if (nodes >= 10_000) {
    return `${(nodes / 10_000).toFixed(1)} 万`;
  }
  return nodes.toLocaleString();
}

export function formatEpoch(ts: number): string {
  if (!ts || !Number.isFinite(ts) || ts <= 0) return '-';
  const d = new Date(ts * 1000);
  if (Number.isNaN(d.getTime())) return '-';
  return d.toISOString().slice(0, 10);
}

export function formatUnixTime(ts: number): string {
  if (!ts || !Number.isFinite(ts) || ts <= 0) return '-';
  const d = new Date(ts * 1000);
  if (Number.isNaN(d.getTime())) return '-';
  const pad = (n: number) => String(n).padStart(2, '0');
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function formatShortTime(ts: string, nowMs: number = Date.now()): string {
  if (typeof ts !== 'string' || !ts.trim()) return '';
  try {
    const d = new Date(ts);
    if (Number.isNaN(d.getTime())) return ts;
    const safeNow = Number.isFinite(nowMs) ? nowMs : Date.now();
    const diffSec = Math.max(0, Math.floor((safeNow - d.getTime()) / 1000));
    if (diffSec < 60) return '刚刚';
    if (diffSec < 3600) return `${Math.floor(diffSec / 60)} 分钟前`;
    if (diffSec < 86400) return `${Math.floor(diffSec / 3600)} 小时前`;
    return `${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')} ${String(
      d.getHours()
    ).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
  } catch {
    return ts;
  }
}

export function formatCompactTime(
  ts: string,
  nowMs: number = Date.now()
): { main: string; rel: string } {
  if (typeof ts !== 'string' || !ts.trim()) return { main: '', rel: '' };
  try {
    const d = new Date(ts);
    if (Number.isNaN(d.getTime())) return { main: ts, rel: '' };
    const pad = (n: number) => String(n).padStart(2, '0');
    const main = `${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(
      d.getMinutes()
    )}:${pad(d.getSeconds())}`;
    const safeNow = Number.isFinite(nowMs) ? nowMs : Date.now();
    const diff = Math.max(0, Math.floor((safeNow - d.getTime()) / 1000));
    const rel =
      diff < 60
        ? '刚刚'
        : diff < 3600
          ? `${Math.floor(diff / 60)} 分钟前`
          : diff < 86400
            ? `${Math.floor(diff / 3600)} 小时前`
            : `${Math.floor(diff / 86400)} 天前`;
    return { main, rel };
  } catch {
    return { main: ts, rel: '' };
  }
}

export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms) || ms <= 0) return '0 ms';
  if (ms >= 1000) return `${(ms / 1000).toFixed(2)} s`;
  return `${ms} ms`;
}

export function formatElapsed(sec: number): string {
  const s = Number.isFinite(sec) ? Math.max(0, Math.floor(sec)) : 0;
  const mins = Math.floor(s / 60);
  const rem = s % 60;
  return `${String(mins).padStart(2, '0')}:${String(rem).padStart(2, '0')}`;
}

export function computeJobElapsedSec(
  job: Pick<ActiveJob, 'state' | 'elapsed_seconds' | 'started_at'>,
  nowMs: number,
  fetchedAtMs: number
): number {
  const delta =
    job.state === 'paused' || !Number.isFinite(nowMs) || !Number.isFinite(fetchedAtMs)
      ? 0
      : Math.max(0, Math.floor((nowMs - fetchedAtMs) / 1000));
  if (typeof job.elapsed_seconds === 'number' && Number.isFinite(job.elapsed_seconds)) {
    return Math.max(0, job.elapsed_seconds) + delta;
  }
  if (typeof job.started_at !== 'string' || !job.started_at.trim()) {
    return 0;
  }
  const startedMs = new Date(job.started_at).getTime();
  if (!Number.isFinite(nowMs) || !Number.isFinite(startedMs)) {
    return 0;
  }
  return Math.max(0, Math.floor((nowMs - startedMs) / 1000));
}
