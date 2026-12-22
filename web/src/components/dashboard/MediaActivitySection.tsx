import { memo, useId, useState } from 'react';
import { ArrowRight, ExternalLink, Film, ShieldCheck, Trash2 } from 'lucide-react';
import type { ModuleTabKey } from '../../types/common';
import type { DashboardMediaResp, MediaActivityRecord } from '../../types/dashboard';
import { formatShortTime } from '../../utils/format';
import { CollapsiblePanel } from '../ui/CollapsiblePanel';
import { Skeleton } from '../ui/Status';
import { formatActivitySecondaryLabel, formatDashboardBytes } from './dashboardHelpers';

function PosterThumb({
  url,
  title,
  tone,
}: {
  url?: string | null;
  title: string;
  tone: 'add' | 'del' | 'warn';
}) {
  const [failed, setFailed] = useState(false);
  const src = url || undefined;
  if (src && !failed) {
    return (
      <img
        src={src}
        alt={title}
        loading="lazy"
        onError={() => setFailed(true)}
        className="h-10 w-8 rounded-[6px] object-cover border border-border-subtle shrink-0 bg-surface-subtle"
      />
    );
  }
  return (
    <div className="h-10 w-8 rounded-[6px] border border-border-subtle bg-surface-subtle text-ink-muted flex items-center justify-center shrink-0">
      {tone === 'add' ? (
        <Film className="h-3.5 w-3.5" aria-hidden="true" />
      ) : tone === 'warn' ? (
        <ShieldCheck className="h-3.5 w-3.5" aria-hidden="true" />
      ) : (
        <Trash2 className="h-3.5 w-3.5" aria-hidden="true" />
      )}
    </div>
  );
}

function ActivityRow({ rec, kind }: { rec: MediaActivityRecord; kind: 'added' | 'deleted' }) {
  const [expanded, setExpanded] = useState(false);
  const pathPanelId = useId();
  const isFolderDel = rec.action === 'folder_deleted';
  const isSpared = rec.action === 'spared';
  const isWash = rec.action === 'updated';
  const tone: 'add' | 'del' | 'warn' = kind === 'added' ? 'add' : isSpared ? 'warn' : 'del';
  const secondaryLabel = formatActivitySecondaryLabel(rec);
  const fullPathLabel = rec.rel_path || rec.file_name;
  const canExpandPath = Boolean(fullPathLabel && fullPathLabel !== secondaryLabel);

  const statusLabel =
    kind === 'added'
      ? isWash
        ? '洗版更新'
        : '新增入库'
      : isSpared
        ? '同名保护'
        : isFolderDel
          ? '整目录合并移除'
          : '单集移除';

  const dotCls =
    kind === 'added'
      ? isWash
        ? 'bg-ink-muted'
        : 'bg-surface-success-solid'
      : isSpared
        ? 'bg-surface-warning-solid'
        : 'bg-surface-danger-solid';

  return (
    <div className="group flex items-center gap-3.5 px-4 py-3 hover:bg-surface-subtle/60 transition-colors duration-100">
      <PosterThumb url={rec.poster_url} title={rec.media_title} tone={tone} />
      <div className="min-w-0 flex-1">
        <div className="flex items-baseline gap-1.5 min-w-0">
          {rec.emby_web_url ? (
            <a
              href={rec.emby_web_url}
              target="_blank"
              rel="noreferrer"
              className="font-semibold text-[13.5px] text-ink-primary hover:underline truncate inline-flex items-center gap-1"
            >
              <span className="truncate">{rec.media_title || rec.file_name}</span>
              <ExternalLink
                className="h-3 w-3 shrink-0 text-ink-muted opacity-70"
                aria-hidden="true"
              />
            </a>
          ) : (
            <span className="font-semibold text-[13.5px] text-ink-primary truncate">
              {rec.media_title || rec.file_name}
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
                aria-expanded={expanded}
                aria-controls={expanded ? pathPanelId : undefined}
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
          <CollapsiblePanel open={expanded} id={pathPanelId}>
            <div className="mt-1 rounded-md border border-border-subtle bg-surface-subtle/70 px-2 py-1 font-mono text-[11px] text-ink-secondary break-all select-all">
              {fullPathLabel}
            </div>
          </CollapsiblePanel>
        )}
      </div>

      <div className="shrink-0 text-right pl-1">
        <div className="inline-flex items-center gap-1 text-[11.5px] sm:text-xs font-medium text-ink-secondary whitespace-nowrap">
          <span aria-hidden="true" className={`h-1.5 w-1.5 rounded-full shrink-0 ${dotCls}`} />
          <span>{statusLabel}</span>
        </div>
        <div className="mt-0.5 text-[11px] sm:text-[11.5px] text-ink-muted tabular-nums whitespace-nowrap">
          {formatShortTime(rec.created_at)}
        </div>
      </div>
    </div>
  );
}

interface ActivityFeedPanelProps {
  title: string;
  actionLabel: string;
  emptyLabel: string;
  kind: 'added' | 'deleted';
  records: MediaActivityRecord[] | undefined;
  isLoading: boolean;
  onNavigateRecords: () => void;
}

function ActivityFeedPanel({
  title,
  actionLabel,
  emptyLabel,
  kind,
  records,
  isLoading,
  onNavigateRecords,
}: ActivityFeedPanelProps) {
  return (
    <section className="space-y-3">
      <div className="flex items-center justify-between gap-2">
        <div className="flex items-center gap-2">
          <h2 className="text-[15.5px] font-semibold tracking-[-0.015em] text-ink-primary">
            {title}
          </h2>
          <span className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] font-normal text-ink-secondary tabular-nums">
            {records?.length ?? 0}
          </span>
        </div>
        <button
          type="button"
          onClick={onNavigateRecords}
          className="inline-flex items-center justify-center gap-1 min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
        >
          <span>{actionLabel}</span>
          <ArrowRight className="h-3.5 w-3.5" aria-hidden="true" />
        </button>
      </div>

      <div className="rounded-[14px] border border-border-default surface-card overflow-hidden">
        <div className="inset-divider-list max-h-[420px] overflow-y-auto sf-no-scrollbar overscroll-y-contain">
          {isLoading ? (
            <div className="p-4 space-y-3">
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
          ) : !records?.length ? (
            <div className="py-10 text-center text-sm text-ink-muted">{emptyLabel}</div>
          ) : (
            records.slice(0, 10).map((rec) => <ActivityRow key={rec.id} rec={rec} kind={kind} />)
          )}
        </div>
      </div>
    </section>
  );
}

interface MediaActivitySectionProps {
  mediaData: DashboardMediaResp | null;
  loadingMedia: boolean;
  onNavigate: (tab: ModuleTabKey) => void;
}

export const MediaActivitySection = memo(function MediaActivitySection({
  mediaData,
  loadingMedia,
  onNavigate,
}: MediaActivitySectionProps) {
  const isInitialLoading = loadingMedia && !mediaData;
  const navigateRecords = () => onNavigate('records');

  return (
    <div className="grid grid-cols-1 lg:grid-cols-2 gap-6 items-start">
      <ActivityFeedPanel
        title="最近新增与洗版"
        actionLabel="同步记录"
        emptyLabel="暂无新增入库动态"
        kind="added"
        records={mediaData?.recent_added}
        isLoading={isInitialLoading}
        onNavigateRecords={navigateRecords}
      />

      <ActivityFeedPanel
        title="最近删除与清理"
        actionLabel="全部记录"
        emptyLabel="暂无删除与回收记录"
        kind="deleted"
        records={mediaData?.recent_deleted}
        isLoading={isInitialLoading}
        onNavigateRecords={navigateRecords}
      />
    </div>
  );
});
