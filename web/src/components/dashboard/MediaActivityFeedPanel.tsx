import { useId } from 'react';
import { ArrowRight } from 'lucide-react';
import type { MediaActivityRecord } from '../../types/dashboard';
import { Skeleton } from '../ui/Status';
import { MediaActivityRow } from './MediaActivityRow';
import { MAX_ACTIVITY_FEED_ITEMS, type ActivityFeedKind } from './mediaActivityHelpers';

interface MediaActivityFeedPanelProps {
  title: string;
  actionLabel: string;
  emptyLabel: string;
  kind: ActivityFeedKind;
  records: MediaActivityRecord[] | undefined;
  isLoading: boolean;
  onNavigateRecords: () => void;
}

export function MediaActivityFeedPanel({
  title,
  actionLabel,
  emptyLabel,
  kind,
  records,
  isLoading,
  onNavigateRecords,
}: MediaActivityFeedPanelProps) {
  const headingId = useId();
  const safeRecords = Array.isArray(records) ? records : [];
  const visibleRecords = safeRecords.slice(0, MAX_ACTIVITY_FEED_ITEMS);
  const hasRecords = !isLoading && visibleRecords.length > 0;

  return (
    <section aria-labelledby={headingId} className="space-y-3">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <h2
            id={headingId}
            className="text-[15.5px] font-semibold tracking-[-0.015em] text-ink-primary"
          >
            {title}
          </h2>
          <span
            aria-live="polite"
            className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] font-normal text-ink-secondary tabular-nums"
          >
            {safeRecords.length}
          </span>
        </div>
        <button
          type="button"
          onClick={onNavigateRecords}
          className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md text-xs font-medium text-ink-secondary hover:text-ink-primary focus-visible:outline-offset-2 transition-colors"
        >
          <span>{actionLabel}</span>
          <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      <div className="rounded-[14px] border border-border-default surface-card overflow-hidden">
        <div
          tabIndex={hasRecords ? 0 : undefined}
          role={hasRecords ? 'region' : undefined}
          aria-label={hasRecords ? `${title}列表` : undefined}
          className="max-h-[420px] overflow-y-auto sf-no-scrollbar overscroll-y-contain focus-visible:outline-offset-[-2px]"
        >
          {isLoading ? (
            <div role="status" aria-busy="true" className="p-4 space-y-3">
              <span className="sr-only">加载{title}...</span>
              {[0, 1, 2].map((idx) => (
                <div key={idx} className="flex items-center gap-3.5">
                  <Skeleton className="h-10 w-8 rounded-[6px] shrink-0" />
                  <div className="flex-1 space-y-2">
                    <Skeleton className="h-3.5 w-2/3" />
                    <Skeleton className="h-3 w-1/2" />
                  </div>
                </div>
              ))}
            </div>
          ) : !hasRecords ? (
            <div aria-live="polite" className="py-10 text-center text-sm text-ink-muted">
              {emptyLabel}
            </div>
          ) : (
            <ul className="inset-divider-list">
              {visibleRecords.map((rec) => (
                <li key={rec.id}>
                  <MediaActivityRow rec={rec} kind={kind} />
                </li>
              ))}
            </ul>
          )}
        </div>
      </div>
    </section>
  );
}
