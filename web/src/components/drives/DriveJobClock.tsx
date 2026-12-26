import type { ActiveJob } from '../../types/common';
import { formatElapsed } from '../../utils/format';
import { useJobElapsed } from '../../hooks/useJobElapsed';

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
  const rawElapsedSec = useJobElapsed(job, fetchedAt);
  const elapsedSec = Number.isFinite(rawElapsedSec) ? Math.max(0, rawElapsedSec) : 0;
  const speed =
    showSpeed && !isPaused && job.processed > 0 && elapsedSec >= 2
      ? Math.round(job.processed / elapsedSec)
      : 0;
  return (
    <>
      {speed > 0 && (
        <span className="tabular-nums">
          {speed.toLocaleString()} {job.kind === 'drive_dedupe' ? '项/秒' : '节点/秒'}
        </span>
      )}
      <time className={className ? `${className} tabular-nums` : 'tabular-nums'}>
        {formatElapsed(elapsedSec)}
      </time>
    </>
  );
}
