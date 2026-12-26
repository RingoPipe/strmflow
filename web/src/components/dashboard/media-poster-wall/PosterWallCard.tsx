import { memo } from 'react';
import { Film, Star } from 'lucide-react';
import type { DashboardMediaResp } from '../../../types/dashboard';
import {
  sanitizeExternalHttpUrl,
  sanitizePosterUrl,
  toSafeNonNegativeInt,
} from '../dashboardHelpers';

export type PosterWallItem = DashboardMediaResp['latest_items'][number];

interface PosterWallCardProps {
  item: PosterWallItem;
  itemKey: string;
  imgBroken: boolean;
  onImageError: (itemKey: string, failedUrl: string) => void;
}

export const PosterWallCard = memo(function PosterWallCard({
  item,
  itemKey,
  imgBroken,
  onImageError,
}: PosterWallCardProps) {
  const posterSrc = sanitizePosterUrl(item.poster_url);
  const hasRealPoster = Boolean(posterSrc && !imgBroken);
  const displayName = (typeof item.name === 'string' && item.name.trim()) || '未命名项目';
  const libraryName = typeof item.library_name === 'string' ? item.library_name.trim() : '';
  const validRating =
    typeof item.rating === 'number' && Number.isFinite(item.rating) && item.rating > 0
      ? item.rating
      : null;
  const validChildCount = toSafeNonNegativeInt(item.child_count);
  const validYear =
    typeof item.year === 'number' && Number.isFinite(item.year) && item.year > 0
      ? Math.trunc(item.year)
      : null;
  const safeEmbyUrl = sanitizeExternalHttpUrl(item.emby_web_url);
  const cardClassName = 'group block w-full space-y-1.5 rounded-lg focus-visible:outline-offset-2';

  const content = (
    <>
      <div className="relative aspect-[2/3] w-full overflow-hidden rounded-[9px] border border-border-subtle bg-surface-subtle transition-transform duration-200 ease-[var(--ease-out-expo)] group-hover:-translate-y-0.5 group-focus-visible:-translate-y-0.5">
        {hasRealPoster && posterSrc ? (
          <img
            src={posterSrc}
            alt={displayName}
            loading="lazy"
            decoding="async"
            onError={() => onImageError(itemKey, posterSrc)}
            className="h-full w-full object-cover transition-transform duration-300 ease-[var(--ease-out-expo)] group-hover:scale-[1.035]"
          />
        ) : (
          <div className="h-full w-full flex flex-col items-center justify-center p-2.5 text-center bg-surface-subtle">
            <Film className="h-5 w-5 text-ink-muted/60 mb-1.5" aria-hidden="true" />
            {libraryName && (
              <span className="text-[10.5px] text-ink-muted truncate max-w-full">
                {libraryName}
              </span>
            )}
          </div>
        )}

        {validRating !== null ? (
          <span
            className={`absolute top-1.5 left-1.5 inline-flex items-center gap-0.5 rounded px-1.5 py-0.5 font-mono text-[10px] font-medium tabular-nums ${
              hasRealPoster
                ? 'bg-surface-scrim/65 text-white'
                : 'border border-border-default bg-surface-card/90 text-ink-primary'
            }`}
          >
            <Star className="h-2.5 w-2.5 fill-amber-400 text-amber-400" aria-hidden="true" />
            <span className="sr-only">评分 </span>
            {validRating.toFixed(1)}
          </span>
        ) : null}

        {validChildCount > 0 ? (
          <span
            className={`absolute top-1.5 right-1.5 rounded px-1.5 py-0.5 font-mono text-[10px] font-medium tabular-nums ${
              hasRealPoster
                ? 'bg-surface-scrim/65 text-white'
                : 'border border-border-default bg-surface-card/90 text-ink-secondary'
            }`}
          >
            {validChildCount}集
          </span>
        ) : null}

        {hasRealPoster && libraryName && (
          <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/75 via-black/25 to-transparent px-2 pt-5 pb-1.5">
            <span className="text-[10px] text-white/90 truncate block">{libraryName}</span>
          </div>
        )}
      </div>

      <div className="space-y-0.5 px-0.5">
        <div
          className={`text-xs font-medium leading-snug text-ink-primary truncate${
            safeEmbyUrl ? ' group-hover:underline group-focus-visible:underline' : ''
          }`}
          title={displayName}
        >
          {displayName}
        </div>
        <div className="text-[11px] text-ink-muted tabular-nums flex items-center justify-between">
          <span>
            {validYear !== null ? (
              <>
                {validYear}
                <span className="sr-only"> 年</span>
              </>
            ) : (
              <>
                <span aria-hidden="true">-</span>
                <span className="sr-only">年份未知</span>
              </>
            )}
          </span>
          <span>{item.item_type === 'Movie' ? '电影' : '剧集'}</span>
        </div>
      </div>
    </>
  );

  if (safeEmbyUrl) {
    return (
      <a href={safeEmbyUrl} target="_blank" rel="noopener noreferrer" className={cardClassName}>
        {content}
      </a>
    );
  }

  return <div className={cardClassName}>{content}</div>;
});
