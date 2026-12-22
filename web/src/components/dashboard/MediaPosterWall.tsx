import { memo, useEffect, useMemo, useRef, useState } from 'react';
import { ExternalLink, Film, Star } from 'lucide-react';
import type { ModuleTabKey } from '../../types/common';
import type { DashboardMediaResp } from '../../types/dashboard';
import { Skeleton } from '../ui/Status';
import { ToggleButton, ToggleButtonGroup } from '../ui/ToggleButtonGroup';
import { btnSecondaryCls } from '../ui/styles';
import { filterVisibleWall } from './dashboardHelpers';

interface MediaPosterWallProps {
  mediaData: DashboardMediaResp | null;
  loadingMedia: boolean;
  allLibraries: string[];
  onNavigate: (tab: ModuleTabKey) => void;
}

export const MediaPosterWall = memo(function MediaPosterWall({
  mediaData,
  loadingMedia,
  allLibraries,
  onNavigate,
}: MediaPosterWallProps) {
  const [selectedLib, setSelectedLib] = useState<string>('ALL');
  const [wallExpanded, setWallExpanded] = useState(false);
  const [posterErrIds, setPosterErrIds] = useState<Record<string, boolean>>({});
  const stripRef = useRef<HTMLDivElement>(null);

  const activeLib =
    selectedLib === 'ALL' || allLibraries.includes(selectedLib) ? selectedLib : 'ALL';

  const visibleWall = useMemo(
    () => filterVisibleWall(mediaData, activeLib),
    [mediaData, activeLib]
  );
  const canExpand = visibleWall.length > 8;
  const isExpanded = wallExpanded && canExpand;

  useEffect(() => {
    if (stripRef.current) {
      stripRef.current.scrollLeft = 0;
    }
  }, [activeLib]);

  useEffect(() => {
    const el = stripRef.current;
    if (!el || isExpanded) return;
    const handleWheel = (event: WheelEvent) => {
      if (el.scrollWidth <= el.clientWidth) return;
      if (Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
      event.preventDefault();
      el.scrollLeft += event.deltaY;
    };
    el.addEventListener('wheel', handleWheel, { passive: false });
    return () => el.removeEventListener('wheel', handleWheel);
  }, [isExpanded, visibleWall.length]);

  const expandButton = canExpand ? (
    <button
      type="button"
      aria-expanded={isExpanded}
      onClick={() => setWallExpanded((v) => !v)}
      className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-7 rounded-md border border-border-default bg-surface-card px-2.5 py-1 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary transition-colors tabular-nums shrink-0"
    >
      {isExpanded ? '收起为单行' : `展开全部 (${visibleWall.length})`}
    </button>
  ) : null;

  return (
    <section className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-2">
          <h2 className="text-[15.5px] font-semibold tracking-[-0.015em] text-ink-primary">
            媒体库海报墙
          </h2>
          {mediaData?.emby_connected && (
            <span className="min-w-[26px] text-center rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] font-normal text-ink-secondary tabular-nums">
              {visibleWall.length}
            </span>
          )}
        </div>

        <div className="flex items-center gap-3 shrink-0">
          {allLibraries.length <= 1 && expandButton}

          {mediaData?.emby_summaries?.[0]?.public_host && (
            <a
              href={mediaData.emby_summaries[0].public_host}
              target="_blank"
              rel="noreferrer"
              className="inline-flex items-center gap-1 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors shrink-0"
            >
              <span>打开 Emby</span>
              <ExternalLink className="h-3 w-3" aria-hidden="true" />
            </a>
          )}
        </div>
      </div>

      {allLibraries.length > 1 && (
        <div
          data-testid="poster-wall-toolbar"
          className="flex flex-wrap items-center justify-between gap-2 min-h-[34px]"
        >
          <ToggleButtonGroup
            ariaLabel="按媒体库筛选"
            className="inline-flex flex-wrap items-center rounded-lg border border-border-default bg-surface-subtle p-0.5 text-xs"
          >
            <ToggleButton
              pressed={activeLib === 'ALL'}
              onClick={() => setSelectedLib('ALL')}
              className={`inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md px-2.5 py-1 font-medium transition-colors duration-150 ${
                activeLib === 'ALL'
                  ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary border border-border-default'
                  : 'border border-transparent text-ink-muted hover:text-ink-primary'
              }`}
            >
              全部
            </ToggleButton>
            {allLibraries.map((lib) => (
              <ToggleButton
                key={lib}
                pressed={activeLib === lib}
                onClick={() => setSelectedLib(lib)}
                className={`inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-0 lg:min-w-0 rounded-md px-2.5 py-1 font-medium transition-colors duration-150 ${
                  activeLib === lib
                    ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary border border-border-default'
                    : 'border border-transparent text-ink-muted hover:text-ink-primary'
                }`}
              >
                {lib}
              </ToggleButton>
            ))}
          </ToggleButtonGroup>

          <div className="shrink-0">{expandButton}</div>
        </div>
      )}

      <div className="rounded-[14px] border border-border-default surface-card p-4">
        {loadingMedia && !mediaData ? (
          <div className="flex gap-3.5 overflow-hidden pb-1.5">
            {[0, 1, 2, 3, 4, 5, 6, 7].map((idx) => (
              <div key={idx} className="w-[116px] shrink-0 space-y-2">
                <Skeleton className="aspect-[2/3] w-full rounded-lg" />
                <Skeleton className="h-3 w-4/5" />
                <Skeleton className="h-2.5 w-1/2" />
              </div>
            ))}
          </div>
        ) : !mediaData?.emby_connected ? (
          <div className="min-h-[214px] flex flex-col items-center justify-center text-center space-y-2.5">
            <div className="text-sm text-ink-muted">暂未连接到 Emby 媒体服务器</div>
            <button type="button" onClick={() => onNavigate('emby')} className={btnSecondaryCls}>
              前往配置 Emby
            </button>
          </div>
        ) : visibleWall.length === 0 ? (
          <div className="min-h-[214px] flex items-center justify-center text-center text-sm text-ink-muted">
            该媒体库暂无入库项目
          </div>
        ) : (
          <div
            ref={stripRef}
            className={
              isExpanded
                ? 'grid grid-cols-2 sm:grid-cols-4 md:grid-cols-6 lg:grid-cols-8 xl:grid-cols-10 gap-3 sm:gap-3.5'
                : 'flex gap-3 sm:gap-3.5 overflow-x-auto sf-no-scrollbar pb-0.5'
            }
          >
            {visibleWall.map((item) => {
              const posterSrc = item.poster_url || undefined;
              const imgBroken = posterErrIds[item.item_id];
              const hasRealPoster = Boolean(posterSrc && !imgBroken);
              return (
                <a
                  key={`${item.server_id}-${item.item_id}`}
                  href={item.emby_web_url || '#'}
                  target="_blank"
                  rel="noreferrer"
                  className={`group block space-y-1.5 rounded-lg ${
                    isExpanded ? 'min-w-0' : 'w-[116px] shrink-0'
                  }`}
                >
                  <div className="relative aspect-[2/3] w-full overflow-hidden rounded-[9px] border border-border-subtle bg-surface-subtle transition-transform duration-200 ease-[var(--ease-out-expo)] group-hover:-translate-y-0.5">
                    {hasRealPoster ? (
                      <img
                        src={posterSrc}
                        alt={item.name}
                        loading="lazy"
                        decoding="async"
                        onError={() =>
                          setPosterErrIds((prev) => ({ ...prev, [item.item_id]: true }))
                        }
                        className="h-full w-full object-cover transition-transform duration-300 ease-[var(--ease-out-expo)] group-hover:scale-[1.035]"
                      />
                    ) : (
                      <div className="h-full w-full flex flex-col items-center justify-center p-2.5 text-center bg-surface-subtle">
                        <Film className="h-5 w-5 text-ink-muted/60 mb-1.5" aria-hidden="true" />
                        {item.library_name && (
                          <span className="text-[10.5px] text-ink-muted truncate max-w-full">
                            {item.library_name}
                          </span>
                        )}
                      </div>
                    )}

                    {item.rating && item.rating > 0 ? (
                      <span
                        className={`absolute top-1.5 left-1.5 inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 font-mono text-[10px] font-medium tabular-nums ${
                          hasRealPoster
                            ? 'bg-surface-scrim/65 text-white'
                            : 'border border-border-default bg-surface-card/90 text-ink-primary'
                        }`}
                      >
                        <Star
                          className="h-2.5 w-2.5 fill-amber-400 text-amber-400"
                          aria-hidden="true"
                        />
                        {item.rating.toFixed(1)}
                      </span>
                    ) : null}

                    {item.child_count && item.child_count > 0 ? (
                      <span
                        className={`absolute top-1.5 right-1.5 rounded px-1.5 py-0.5 font-mono text-[10px] font-medium tabular-nums ${
                          hasRealPoster
                            ? 'bg-surface-scrim/65 text-white'
                            : 'border border-border-default bg-surface-card/90 text-ink-secondary'
                        }`}
                      >
                        {item.child_count}集
                      </span>
                    ) : null}

                    {hasRealPoster && item.library_name && (
                      <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/75 via-black/25 to-transparent px-2 pt-5 pb-1.5">
                        <span className="text-[10px] text-white/90 truncate block">
                          {item.library_name}
                        </span>
                      </div>
                    )}
                  </div>

                  <div className="space-y-0.5 px-0.5">
                    <div
                      className="text-xs font-medium leading-snug text-ink-primary truncate group-hover:underline"
                      title={item.name}
                    >
                      {item.name}
                    </div>
                    <div className="text-[11px] text-ink-muted tabular-nums flex items-center justify-between">
                      <span>{item.year || '-'}</span>
                      <span>{item.item_type === 'Movie' ? '电影' : '剧集'}</span>
                    </div>
                  </div>
                </a>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
});
