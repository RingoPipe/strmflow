import { useId, useState } from 'react';
import { ExternalLink } from 'lucide-react';
import type { MediaActivityRecord } from '../../types/dashboard';
import { formatShortTime } from '../../utils/format';
import { CollapsiblePanel } from '../ui/CollapsiblePanel';
import { formatDashboardBytes } from './dashboardHelpers';
import { MediaActivityPosterThumb } from './MediaActivityPosterThumb';
import { getActivityRowPresentation, type ActivityFeedKind } from './mediaActivityHelpers';

interface MediaActivityRowProps {
  rec: MediaActivityRecord;
  kind: ActivityFeedKind;
}

export function MediaActivityRow({ rec, kind }: MediaActivityRowProps) {
  const [expanded, setExpanded] = useState(false);
  const pathPanelId = useId();
  const { tone, statusLabel, dotClassName, secondaryLabel, fullPathLabel, canExpandPath } =
    getActivityRowPresentation(rec, kind);
  const isExpanded = canExpandPath && expanded;
  const displayTitle = rec.media_title || rec.file_name;

  return (
    <div className="group flex items-center gap-3.5 px-4 py-3 hover:bg-surface-subtle/60 transition-colors duration-100">
      <MediaActivityPosterThumb url={rec.poster_url} title={displayTitle} tone={tone} />
      <div className="min-w-0 flex-1">
        <div className="flex items-baseline gap-1.5 min-w-0">
          {rec.emby_web_url ? (
            <a
              href={rec.emby_web_url}
              target="_blank"
              rel="noopener noreferrer"
              className="font-semibold text-[13.5px] text-ink-primary hover:underline rounded-sm focus-visible:outline-offset-2 truncate inline-flex items-center gap-1"
            >
              <span className="truncate">{displayTitle}</span>
              <ExternalLink
                className="h-3 w-3 shrink-0 text-ink-muted opacity-70"
                aria-hidden="true"
              />
            </a>
          ) : (
            <span className="font-semibold text-[13.5px] text-ink-primary truncate">
              {displayTitle}
            </span>
          )}
          {rec.episode_label && (
            <span className="text-xs text-ink-muted tabular-nums shrink-0 inline-flex items-center gap-1">
              <span aria-hidden="true">·</span>
              <span>{rec.episode_label}</span>
            </span>
          )}
          {rec.meta_gc_count > 0 && (
            <span className="text-xs text-ink-muted tabular-nums shrink-0 inline-flex items-center gap-1">
              <span aria-hidden="true">·</span>
              <span>GC {rec.meta_gc_count}</span>
            </span>
          )}
        </div>
        <div
          className="mt-0.5 flex items-center gap-1.5 text-xs text-ink-muted min-w-0 tabular-nums"
          title={fullPathLabel}
        >
          {secondaryLabel &&
            (canExpandPath ? (
              <button
                type="button"
                aria-expanded={isExpanded}
                aria-controls={pathPanelId}
                onClick={() => setExpanded((v) => !v)}
                className="min-w-0 truncate text-left hover:text-ink-secondary transition-colors cursor-pointer rounded-sm focus-visible:underline"
              >
                {secondaryLabel}
              </button>
            ) : (
              <span className="min-w-0 truncate">{secondaryLabel}</span>
            ))}
          {rec.task_name && (
            <>
              {secondaryLabel && (
                <span aria-hidden="true" className="shrink-0">
                  ·
                </span>
              )}
              <span className="min-w-0 truncate">{rec.task_name}</span>
            </>
          )}
          {rec.file_size > 0 && (
            <>
              {(secondaryLabel || rec.task_name) && (
                <span aria-hidden="true" className="shrink-0">
                  ·
                </span>
              )}
              <span className="shrink-0">{formatDashboardBytes(rec.file_size)}</span>
            </>
          )}
        </div>
        {fullPathLabel && (
          <CollapsiblePanel open={isExpanded} id={pathPanelId}>
            <div className="mt-1 rounded-md border border-border-subtle bg-surface-subtle/70 px-2 py-1 font-mono text-[11px] text-ink-secondary break-all select-all">
              {fullPathLabel}
            </div>
          </CollapsiblePanel>
        )}
      </div>

      <div className="shrink-0 text-right pl-1">
        <div className="inline-flex items-center gap-1 text-[11.5px] sm:text-xs font-medium text-ink-secondary whitespace-nowrap">
          <span
            aria-hidden="true"
            className={`h-1.5 w-1.5 rounded-full shrink-0 ${dotClassName}`}
          />
          <span>{statusLabel}</span>
        </div>
        <div className="mt-0.5 text-[11px] sm:text-[11.5px] text-ink-muted tabular-nums whitespace-nowrap">
          {formatShortTime(rec.created_at)}
        </div>
      </div>
    </div>
  );
}
