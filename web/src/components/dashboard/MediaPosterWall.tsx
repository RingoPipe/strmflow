import { memo, useId } from 'react';
import type { ModuleTabKey } from '../../types/common';
import type { DashboardMediaResp } from '../../types/dashboard';
import { sanitizeExternalHttpUrl, sanitizePosterUrl } from './dashboardHelpers';
import { PosterWallCard } from './media-poster-wall/PosterWallCard';
import {
  PosterWallDisconnectedState,
  PosterWallEmptyLibraryState,
  PosterWallLoadingSkeleton,
} from './media-poster-wall/PosterWallEmptyStates';
import { PosterWallHeader } from './media-poster-wall/PosterWallHeader';
import { useMediaPosterWallState } from './media-poster-wall/useMediaPosterWallState';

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
  const headingId = useId();
  const wallListId = useId();
  const safeLibraries = Array.isArray(allLibraries) ? allLibraries : [];
  const {
    activeLib,
    setSelectedLib,
    visibleWall,
    canExpand,
    isExpanded,
    toggleExpanded,
    posterErrUrls,
    handlePosterError,
    stripRef,
  } = useMediaPosterWallState({ mediaData, allLibraries: safeLibraries });
  const publicHost = Array.isArray(mediaData?.emby_summaries)
    ? mediaData.emby_summaries
        .map((summary) => sanitizeExternalHttpUrl(summary?.public_host))
        .find((host): host is string => Boolean(host))
    : undefined;

  return (
    <section aria-labelledby={headingId} className="space-y-3">
      <PosterWallHeader
        headingId={headingId}
        wallListId={wallListId}
        embyConnected={Boolean(mediaData?.emby_connected)}
        publicHost={publicHost}
        allLibraries={safeLibraries}
        activeLib={activeLib}
        onSelectLib={setSelectedLib}
        visibleCount={visibleWall.length}
        canExpand={canExpand}
        isExpanded={isExpanded}
        onToggleExpand={toggleExpanded}
      />

      <div className="rounded-[14px] border border-border-default surface-card p-4">
        {loadingMedia && !mediaData ? (
          <PosterWallLoadingSkeleton />
        ) : !mediaData?.emby_connected ? (
          <PosterWallDisconnectedState onNavigate={onNavigate} />
        ) : visibleWall.length === 0 ? (
          <PosterWallEmptyLibraryState />
        ) : (
          <div
            id={wallListId}
            ref={stripRef}
            role="list"
            aria-label="媒体库海报列表"
            tabIndex={isExpanded ? undefined : 0}
            className={
              isExpanded
                ? 'grid grid-cols-2 sm:grid-cols-4 md:grid-cols-6 lg:grid-cols-8 xl:grid-cols-10 gap-3 sm:gap-3.5'
                : 'flex gap-3 sm:gap-3.5 overflow-x-auto sf-no-scrollbar pb-0.5 focus-visible:outline-offset-2 rounded-lg'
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
                  className={isExpanded ? 'min-w-0' : 'w-[116px] shrink-0'}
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
