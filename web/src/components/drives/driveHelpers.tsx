import type { ActiveJob, DriveDedupeOptions } from '../../types';
import {
  computeJobElapsedSec,
  formatBytes as formatBytesBase,
  formatElapsed,
  formatEpoch,
} from '../../utils/format';
import { useJobElapsed } from '../../hooks/useJobElapsed';

export function formatBytes(bytes: number): string {
  return formatBytesBase(bytes, { style: 'fixed2' });
}

export { formatEpoch, formatElapsed };
export { computeJobElapsedSec as jobElapsedSec };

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
  const isPaused = job.state === 'paused';
  const elapsedSec = useJobElapsed(job, fetchedAt);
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
