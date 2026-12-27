import { memo, useId } from 'react';
import { ChevronLeft, ChevronRight, ExternalLink } from 'lucide-react';
import type { ModuleTabKey } from '../../../types/common';
import type { DashboardMediaResp } from '../../../types/dashboard';
import { MediaPosterWall } from '../MediaPosterWall';
import { sanitizeExternalHttpUrl, sanitizePosterUrl } from '../dashboardHelpers';
import { PosterWallCard } from '../media-poster-wall/PosterWallCard';
import {
  PosterWallDisconnectedState,
  PosterWallEmptyLibraryState,
  PosterWallLoadingSkeleton,
} from '../media-poster-wall/PosterWallEmptyStates';
import { useMediaPosterWallState } from '../media-poster-wall/useMediaPosterWallState';

export interface PosterWallWidgetProps {
  variant: string;
  mediaData: DashboardMediaResp | null;
  loadingMedia: boolean;
  allLibraries: string[];
  onNavigate: (tab: ModuleTabKey) => void;
}

export const PosterWallWidget = memo(function PosterWallWidget({
  variant,
  mediaData,
  loadingMedia,
  allLibraries,
  onNavigate,
}: PosterWallWidgetProps) {
  const headingId = useId();
  const safeLibraries = Array.isArray(allLibraries) ? allLibraries : [];
  const { activeLib, setSelectedLib, visibleWall, posterErrUrls, handlePosterError, stripRef } =
    useMediaPosterWallState({ mediaData, allLibraries: safeLibraries });

  if (variant === 'strip') {
    return (
      <MediaPosterWall
        mediaData={mediaData}
        loadingMedia={loadingMedia}
        allLibraries={safeLibraries}
        onNavigate={onNavigate}
      />
    );
  }

  const publicHost = Array.isArray(mediaData?.emby_summaries)
    ? mediaData.emby_summaries
        .map((summary) => sanitizeExternalHttpUrl(summary?.public_host))
        .find((host): host is string => Boolean(host))
    : undefined;

  const isCompact = variant === 'compact';

  const scrollStrip = (delta: number) => {
    const node = stripRef.current;
    if (node && typeof node.scrollBy === 'function') {
      node.scrollBy({ left: delta, behavior: 'smooth' });
    }
  };

  return (
    <section
      aria-labelledby={headingId}
      className="surface-card rounded-2xl border border-border-default overflow-hidden"
    >
      <div className="px-4 py-3 border-b border-border-subtle flex flex-wrap items-center justify-between gap-2">
        <div className="flex items-center gap-2 min-w-0">
          <h2 id={headingId} className="text-[13.5px] font-semibold text-ink-primary">
            媒体库最新入库
          </h2>
          {mediaData?.emby_connected && (
            <span className="rounded-full bg-surface-subtle px-2 py-0.5 font-mono text-[11px] text-ink-secondary tabular-nums">
              {visibleWall.length}
            </span>
          )}
        </div>

        <div className="flex flex-wrap items-center gap-1.5">
          {mediaData?.emby_connected && safeLibraries.length > 1 && (
            <div
              role="group"
              aria-label="按媒体库筛选"
              className="flex flex-wrap items-center gap-1"
            >
              <button
                type="button"
                aria-pressed={activeLib === 'all'}
                onClick={() => setSelectedLib('all')}
                className={`rounded-md px-2 py-1 text-[11.5px] font-medium transition-colors ${
                  activeLib === 'all'
                    ? 'bg-surface-subtle text-ink-primary border border-border-strong'
                    : 'text-ink-muted hover:text-ink-primary'
                }`}
              >
                全部
              </button>
              {safeLibraries.slice(0, 5).map((lib) => (
                <button
                  key={lib}
                  type="button"
                  aria-pressed={activeLib === lib}
                  onClick={() => setSelectedLib(lib)}
                  className={`rounded-md px-2 py-1 text-[11.5px] font-medium transition-colors ${
                    activeLib === lib
                      ? 'bg-surface-subtle text-ink-primary border border-border-strong'
                      : 'text-ink-muted hover:text-ink-primary'
                  }`}
                >
                  {lib}
                </button>
              ))}
            </div>
          )}

          {isCompact && visibleWall.length > 0 && (
            <div className="hidden sm:inline-flex items-center gap-1 ml-1">
              <button
                type="button"
                onClick={() => scrollStrip(-260)}
                aria-label="向左滚动海报"
                className="inline-flex h-6 w-6 items-center justify-center rounded-md border border-control-border text-ink-secondary hover:text-ink-primary hover:bg-surface-subtle transition-colors"
              >
                <ChevronLeft className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
              <button
                type="button"
                onClick={() => scrollStrip(260)}
                aria-label="向右滚动海报"
                className="inline-flex h-6 w-6 items-center justify-center rounded-md border border-control-border text-ink-secondary hover:text-ink-primary hover:bg-surface-subtle transition-colors"
              >
                <ChevronRight className="h-3.5 w-3.5" aria-hidden="true" />
              </button>
            </div>
          )}

          {publicHost && (
            <a
              href={publicHost}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1 rounded-md px-2 py-1 text-xs font-medium text-ink-secondary hover:text-ink-primary transition-colors"
            >
              <span>打开 Emby</span>
              <ExternalLink className="h-3 w-3" aria-hidden="true" />
            </a>
          )}
        </div>
      </div>

      <div className={isCompact ? 'p-3' : 'p-4'}>
        {loadingMedia && !mediaData ? (
          <PosterWallLoadingSkeleton />
        ) : !mediaData?.emby_connected ? (
          <PosterWallDisconnectedState onNavigate={onNavigate} />
        ) : visibleWall.length === 0 ? (
          <PosterWallEmptyLibraryState />
        ) : (
          <div
            ref={stripRef}
            role="list"
            aria-label="媒体库海报列表"
            tabIndex={isCompact ? 0 : undefined}
            className={
              isCompact
                ? 'flex gap-2.5 overflow-x-auto sf-no-scrollbar pb-0.5 focus-visible:outline-offset-2 rounded-lg'
                : 'grid grid-cols-2 sm:grid-cols-4 md:grid-cols-6 lg:grid-cols-8 gap-3'
            }
          >
            {visibleWall.map((item, idx) => {
              const itemKey = `${item.server_id || 'srv'}-${item.item_id || idx}`;
              const trimmedUrl = sanitizePosterUrl(item.poster_url);
              const imgBroken = Boolean(trimmedUrl && posterErrUrls[itemKey] === trimmedUrl);
              return (
                <div
                  key={itemKey}
                  role="listitem"
                  className={isCompact ? 'w-[86px] shrink-0' : 'min-w-0'}
                >
                  <PosterWallCard
                    item={item}
                    itemKey={itemKey}
                    imgBroken={imgBroken}
                    onImageError={handlePosterError}
                  />
                </div>
              );
            })}
          </div>
        )}
      </div>
    </section>
  );
});
