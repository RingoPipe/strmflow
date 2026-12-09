import { useEffect, useState } from 'react';
import type { ActiveJob, DriveDedupeOptions } from '../../types';

export function formatBytes(bytes: number): string {
  if (!bytes || bytes <= 0) return '0 B';
  const units = ['B', 'KB', 'MB', 'GB', 'TB'];
  let val = bytes;
  let i = 0;
  while (val >= 1024 && i < units.length - 1) {
    val /= 1024;
    i++;
  }
  return `${val.toFixed(i >= 2 ? 2 : 0)} ${units[i]}`;
}

export function formatEpoch(ts: number): string {
  if (!ts || ts <= 0) return '-';
  const d = new Date(ts * 1000);
  if (Number.isNaN(d.getTime())) return '-';
  return d.toISOString().slice(0, 10);
}

export const DEFAULT_DEDUPE_OPTS: DriveDedupeOptions = {
  dry_run: true,
  path_prefix: '',
  merge_duplicate_dirs: true,
  dedupe_identical_files: true,
  size_mismatch_policy: 'smart_by_type',
  clean_zero_byte_files: true,
  clean_empty_dirs: true,
  write_pool_id: '',
  concurrency: 0,
};

export function formatElapsed(sec: number): string {
  const s = Math.max(0, Math.floor(sec));
  const mins = Math.floor(s / 60);
  const rem = s % 60;
  return `${String(mins).padStart(2, '0')}:${String(rem).padStart(2, '0')}`;
}

export function jobElapsedSec(job: ActiveJob, nowTick: number, jobsFetchedAt: number): number {
  const delta =
    job.state === 'paused' ? 0 : Math.max(0, Math.floor((nowTick - jobsFetchedAt) / 1000));
  if (typeof job.elapsed_seconds === 'number') {
    return job.elapsed_seconds + delta;
  }
  return Math.max(0, Math.floor((nowTick - new Date(job.started_at).getTime()) / 1000));
}

export function DriveJobClock({
  job,
  fetchedAt,
  showSpeed = false,
  className = '',
}: {
  job: ActiveJob;
  fetchedAt: number;
  showSpeed?: boolean;
  className?: string;
}) {
  const [tick, setTick] = useState(() => Date.now());
  const isPaused = job.state === 'paused';
  useEffect(() => {
    if (isPaused) return;
    const t = setInterval(() => setTick(Date.now()), 1000);
    return () => clearInterval(t);
  }, [isPaused]);

  const elapsedSec = jobElapsedSec(job, tick, fetchedAt);
  const speed =
    showSpeed && !isPaused && job.processed > 0 && elapsedSec >= 2
      ? Math.round(job.processed / elapsedSec)
      : 0;
  return (
    <>
      {speed > 0 && (
        <span>
          {speed.toLocaleString()} {job.kind === 'drive_dedupe' ? '项/秒' : '节点/秒'}
        </span>
      )}
      <span className={className}>{formatElapsed(elapsedSec)}</span>
    </>
  );
}
