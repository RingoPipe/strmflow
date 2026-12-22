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
