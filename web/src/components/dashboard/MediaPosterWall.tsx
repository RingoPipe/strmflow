import { memo } from 'react';
import type { ModuleTabKey } from '../../types/common';
import type { DashboardMediaResp } from '../../types/dashboard';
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
  const {
    activeLib,
    setSelectedLib,
    visibleWall,
    canExpand,
    isExpanded,
    toggleExpanded,
    posterErrIds,
    handlePosterError,
    stripRef,
  } = useMediaPosterWallState({ mediaData, allLibraries });

  return (
    <section className="space-y-3">
      <PosterWallHeader
        embyConnected={Boolean(mediaData?.emby_connected)}
        publicHost={mediaData?.emby_summaries?.[0]?.public_host}
        allLibraries={allLibraries}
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
            ref={stripRef}
            className={
              isExpanded
                ? 'grid grid-cols-2 sm:grid-cols-4 md:grid-cols-6 lg:grid-cols-8 xl:grid-cols-10 gap-3 sm:gap-3.5'
                : 'flex gap-3 sm:gap-3.5 overflow-x-auto sf-no-scrollbar pb-0.5'
            }
          >
            {visibleWall.map((item) => (
              <PosterWallCard
                key={`${item.server_id}-${item.item_id}`}
                item={item}
                isExpanded={isExpanded}
                imgBroken={Boolean(posterErrIds[item.item_id])}
                onImageError={handlePosterError}
              />
            ))}
          </div>
        )}
      </div>
    </section>
  );
});
