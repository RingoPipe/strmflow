import { useState } from 'react';
import { ArrowDownToLine, ArrowUpCircle, ExternalLink, ShieldCheck, Trash2 } from 'lucide-react';
import type { MediaActivityRecord } from '../../../types/dashboard';
import { formatBytes } from '../../../utils/format';
import { Skeleton } from '../../ui/Status';
import { sanitizeExternalHttpUrl } from '../dashboardHelpers';
import { MediaActivityPosterThumb } from '../MediaActivityPosterThumb';
import {
  formatActivityTimestamp,
  getActivityRowPresentation,
  MAX_ACTIVITY_FEED_ITEMS,
  type ActivityFeedKind,
} from '../mediaActivityHelpers';

export interface ActivityCompactListProps {
  records: MediaActivityRecord[] | undefined;
  resolveKind: (rec: MediaActivityRecord) => ActivityFeedKind;
  isLoading: boolean;
  emptyLabel: string;
  ariaLabel: string;
}

function ActivityStatusIcon({
  action,
  kind,
  label,
}: {
  action: string;
  kind: ActivityFeedKind;
  label: string;
}) {
  if (kind === 'added') {
    if (action === 'updated') {
      return (
        <span
          role="img"
          aria-label={label}
          title={label}
          className="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-border-default bg-surface-subtle text-ink-secondary"
        >
          <ArrowUpCircle className="h-3.5 w-3.5" aria-hidden="true" />
        </span>
      );
    }
    return (
      <span
        role="img"
        aria-label={label}
        title={label}
        className="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-border-success bg-surface-success text-ink-success"
      >
        <ArrowDownToLine className="h-3.5 w-3.5" aria-hidden="true" />
      </span>
    );
  }

  if (action === 'spared') {
    return (
      <span
        role="img"
        aria-label={label}
        title={label}
        className="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-border-warning bg-surface-warning text-ink-warning"
      >
        <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" />
      </span>
    );
  }

  return (
    <span
      role="img"
      aria-label={label}
      title={label}
      className="inline-flex h-7 w-7 shrink-0 items-center justify-center rounded-lg border border-border-danger bg-surface-danger text-ink-danger"
    >
      <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
    </span>
  );
}

export function ActivityCompactList({
  records,
  resolveKind,
  isLoading,
  emptyLabel,
  ariaLabel,
}: ActivityCompactListProps) {
  const [expandedId, setExpandedId] = useState<number | null>(null);
  const safeRecords = Array.isArray(records) ? records : [];
  const visible = safeRecords.slice(0, MAX_ACTIVITY_FEED_ITEMS);

  if (isLoading) {
    return (
      <div role="status" aria-busy="true" className="p-3.5 space-y-2.5">
        <span className="sr-only">加载{ariaLabel}...</span>
        {[0, 1, 2].map((idx) => (
          <div key={idx} className="flex items-center justify-between gap-3">
            <Skeleton className="h-10 w-8 rounded-[6px] shrink-0" />
            <div className="flex-1 space-y-1.5">
              <Skeleton className="h-3.5 w-3/5" />
              <Skeleton className="h-2.5 w-2/5" />
            </div>
            <Skeleton className="h-7 w-7 rounded-lg shrink-0" />
          </div>
        ))}
      </div>
    );
  }

  if (visible.length === 0) {
    return (
      <div aria-live="polite" className="py-9 text-center text-xs text-ink-muted">
        {emptyLabel}
      </div>
    );
  }

  return (
    <div
      tabIndex={0}
      role="region"
      aria-label={ariaLabel}
      className="max-h-[380px] overflow-y-auto sf-no-scrollbar overscroll-y-contain focus-visible:outline-offset-[-2px]"
    >
      <ul className="inset-divider-list">
        {visible.map((rec) => {
          const kind = resolveKind(rec);
          const pres = getActivityRowPresentation(rec, kind);
          const title = rec.media_title?.trim() || rec.file_name?.trim() || '未命名媒体';
          const safeEmbyUrl = sanitizeExternalHttpUrl(rec.emby_web_url);
          const isExpanded = expandedId === rec.id;
          const sizeText =
            rec.file_size > 0 ? formatBytes(rec.file_size, { style: 'dashboard' }) : '';

          return (
            <li
              key={`${kind}-${rec.id}`}
              className="px-4 py-2.5 hover:bg-surface-subtle/60 transition-colors duration-100"
            >
              <div className="flex items-center justify-between gap-3">
                <div className="min-w-0 flex-1 flex items-center gap-3">
                  <MediaActivityPosterThumb url={rec.poster_url} title={title} tone={pres.tone} />
                  <div className="min-w-0 flex-1">
                    <div className="flex items-baseline gap-1.5 min-w-0">
                      {safeEmbyUrl ? (
                        <a
                          href={safeEmbyUrl}
                          target="_blank"
                          rel="noopener noreferrer"
                          title={title}
                          className="text-[13px] font-medium text-ink-primary hover:underline rounded-sm focus-visible:outline-offset-2 truncate inline-flex items-center gap-1"
                        >
                          <span className="truncate">{title}</span>
                          <ExternalLink
                            className="h-3 w-3 shrink-0 text-ink-muted opacity-70"
                            aria-hidden="true"
                          />
                        </a>
                      ) : (
                        <span className="text-[13px] font-medium text-ink-primary truncate">
                          {title}
                        </span>
                      )}
                      {rec.episode_label && (
                        <span className="text-[11px] text-ink-muted tabular-nums shrink-0">
                          {rec.episode_label}
                        </span>
                      )}
                    </div>
                    <div className="mt-0.5 flex flex-wrap items-center gap-x-1.5 text-[11.5px] text-ink-muted">
                      <span className="truncate">{rec.task_name || pres.secondaryLabel}</span>
                      {sizeText && (
                        <>
                          <span aria-hidden="true">·</span>
                          <span className="font-mono tabular-nums shrink-0">{sizeText}</span>
                        </>
                      )}
                      {pres.canExpandPath && (
                        <button
                          type="button"
                          onClick={() => setExpandedId(isExpanded ? null : rec.id)}
                          className="text-[11px] text-ink-secondary hover:text-ink-primary underline underline-offset-2"
                        >
                          {isExpanded ? '收起路径' : '路径'}
                        </button>
                      )}
                    </div>
                    {isExpanded && pres.fullPathLabel && (
                      <div className="mt-1.5 rounded-md bg-surface-subtle px-2 py-1 font-mono text-[11px] text-ink-secondary break-all">
                        {pres.fullPathLabel}
                      </div>
                    )}
                  </div>
                </div>

                <div className="shrink-0 flex items-center gap-2.5">
                  <span className="text-[11.5px] text-ink-muted tabular-nums whitespace-nowrap">
                    {formatActivityTimestamp(rec.created_at)}
                  </span>
                  <ActivityStatusIcon action={rec.action} kind={kind} label={pres.statusLabel} />
                </div>
              </div>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
