import { memo } from 'react';
import { Film, Star } from 'lucide-react';
import type { DashboardMediaResp } from '../../../types/dashboard';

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
  const posterSrc = item.poster_url?.trim() || undefined;
  const hasRealPoster = Boolean(posterSrc && !imgBroken);
  const cardClassName = 'group block w-full space-y-1.5 rounded-lg focus-visible:outline-offset-2';

  const content = (
    <>
      <div className="relative aspect-[2/3] w-full overflow-hidden rounded-[9px] border border-border-subtle bg-surface-subtle transition-transform duration-200 ease-[var(--ease-out-expo)] group-hover:-translate-y-0.5 group-focus-visible:-translate-y-0.5">
        {hasRealPoster && posterSrc ? (
          <img
            src={posterSrc}
            alt={item.name}
            loading="lazy"
            decoding="async"
            onError={() => onImageError(itemKey, posterSrc)}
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
            <Star className="h-2.5 w-2.5 fill-amber-400 text-amber-400" aria-hidden="true" />
            <span className="sr-only">评分 </span>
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
            <span className="text-[10px] text-white/90 truncate block">{item.library_name}</span>
          </div>
        )}
      </div>

      <div className="space-y-0.5 px-0.5">
        <div
          className={`text-xs font-medium leading-snug text-ink-primary truncate${
            item.emby_web_url ? ' group-hover:underline group-focus-visible:underline' : ''
          }`}
          title={item.name}
        >
          {item.name}
        </div>
        <div className="text-[11px] text-ink-muted tabular-nums flex items-center justify-between">
          <span>
            {item.year ? (
              <>
                {item.year}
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

  if (item.emby_web_url) {
    return (
      <a
        href={item.emby_web_url}
        target="_blank"
        rel="noopener noreferrer"
        className={cardClassName}
      >
        {content}
      </a>
    );
  }

  return <div className={cardClassName}>{content}</div>;
});
