import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import type { DashboardMediaResp } from '../../../types/dashboard';
import { filterVisibleWall } from '../dashboardHelpers';

export interface UseMediaPosterWallStateParams {
  mediaData: DashboardMediaResp | null;
  allLibraries: string[];
}

const MAX_TRACKED_POSTER_ERRORS = 200;

export function useMediaPosterWallState({
  mediaData,
  allLibraries,
}: UseMediaPosterWallStateParams) {
  const [selectedLib, setSelectedLib] = useState<string>('ALL');
  const [wallExpanded, setWallExpanded] = useState(false);
  const [posterErrUrls, setPosterErrUrls] = useState<Record<string, string>>({});
  const stripRef = useRef<HTMLDivElement>(null);

  const safeLibraries = Array.isArray(allLibraries) ? allLibraries : [];
  const embyConnected = Boolean(mediaData?.emby_connected);
  const activeLib =
    selectedLib === 'ALL' || safeLibraries.includes(selectedLib) ? selectedLib : 'ALL';

  const visibleWall = useMemo(
    () => filterVisibleWall(mediaData, activeLib),
    [mediaData, activeLib]
  );
  const canExpand = embyConnected && visibleWall.length > 8;
  const isExpanded = wallExpanded && canExpand;

  useEffect(() => {
    if (stripRef.current) {
      stripRef.current.scrollLeft = 0;
    }
  }, [activeLib]);

  useEffect(() => {
    const el = stripRef.current;
    if (!el || isExpanded || !embyConnected) return;
    const handleWheel = (event: WheelEvent) => {
      if (el.scrollWidth <= el.clientWidth) return;
      if (Math.abs(event.deltaY) <= Math.abs(event.deltaX)) return;
      event.preventDefault();
      el.scrollLeft += event.deltaY;
    };
    el.addEventListener('wheel', handleWheel, { passive: false });
    return () => el.removeEventListener('wheel', handleWheel);
  }, [embyConnected, isExpanded, visibleWall.length]);

  const toggleExpanded = useCallback(() => {
    setWallExpanded((prev) => !prev);
  }, []);

  const handlePosterError = useCallback((itemKey: string, failedUrl: string) => {
    setPosterErrUrls((prev) => {
      if (prev[itemKey] === failedUrl) return prev;
      const entries = Object.entries(prev);
      if (entries.length >= MAX_TRACKED_POSTER_ERRORS) {
        const trimmed = Object.fromEntries(
          entries.slice(entries.length - MAX_TRACKED_POSTER_ERRORS + 1)
        );
        return { ...trimmed, [itemKey]: failedUrl };
      }
      return { ...prev, [itemKey]: failedUrl };
    });
  }, []);

  return {
    activeLib,
    setSelectedLib,
    visibleWall,
    canExpand,
    isExpanded,
    toggleExpanded,
    posterErrUrls,
    handlePosterError,
    stripRef,
  };
}
