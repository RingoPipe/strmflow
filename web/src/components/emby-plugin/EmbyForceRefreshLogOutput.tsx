import { LiveStatus } from '../ui/Status';
import { isForceRefreshFailureLog } from './embyForceRefreshHelpers';

interface EmbyForceRefreshLogOutputProps {
  forceLogs: string[];
}

export function EmbyForceRefreshLogOutput({ forceLogs }: EmbyForceRefreshLogOutputProps) {
  return (
    <LiveStatus
      role="log"
      atomic={false}
      className={
        forceLogs.length > 0
          ? 'mt-2 rounded-lg border border-border-default bg-surface-terminal p-2.5 font-mono text-xs space-y-1'
          : 'sr-only'
      }
    >
      {forceLogs.map((l, i) => {
        const isFailure = isForceRefreshFailureLog(l);
        return (
          <div
            key={i}
            className={
              isFailure
                ? 'text-red-700 dark:text-red-400'
                : 'text-emerald-700 dark:text-emerald-400'
            }
          >
            {l}
          </div>
        );
      })}
    </LiveStatus>
  );
}
