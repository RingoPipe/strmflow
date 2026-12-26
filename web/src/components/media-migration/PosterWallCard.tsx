import { useEffect, useState } from 'react';
import { Check, CheckCircle2, Clapperboard, Layers } from 'lucide-react';
import type { MediaCatalogCard } from '../../types/mediaCatalog';
import { cn } from './cn';

interface PosterWallCardProps {
  card: MediaCatalogCard;
  selected: boolean;
  posterBust?: number;
  deferRender?: boolean;
  onToggleSelect: (folderId: string) => void;
  onOpenDetail: (card: MediaCatalogCard) => void;
}

export function PosterWallCard({
  card,
  selected,
  posterBust,
  deferRender = false,
  onToggleSelect,
  onOpenDetail,
}: PosterWallCardProps) {
  const [imgFailed, setImgFailed] = useState(false);
  const displayTitle = (card.title ?? '').trim() || card.folder_name || '未命名媒体';
  const rawPosterUrl = typeof card.poster_url === 'string' ? card.poster_url.trim() : '';
  const posterSrc = rawPosterUrl
    ? posterBust
      ? `${rawPosterUrl}${rawPosterUrl.includes('?') ? '&' : '?'}_v=${posterBust}`
      : rawPosterUrl
    : '';

  useEffect(() => {
    setImgFailed(false);
  }, [posterSrc]);

  const safeExpected =
    Number.isFinite(card.expected_episodes) && card.expected_episodes > 0
      ? card.expected_episodes
      : 0;
  const safePresent =
    Number.isFinite(card.present_episodes) && card.present_episodes > 0 ? card.present_episodes : 0;
  const progressPct =
    safeExpected > 0
      ? Math.max(0, Math.min(100, Math.round((safePresent / safeExpected) * 100)))
      : card.media_kind === 'movie'
        ? 100
        : 0;

  const statusBadge = card.series_ended
    ? { label: '全剧完结', tone: 'bg-surface-success-solid/90 text-white' }
    : card.any_season_ended
      ? { label: '有季完结', tone: 'bg-surface-info-solid/90 text-white' }
      : card.media_kind === 'movie'
        ? { label: '电影', tone: 'bg-surface-scrim/75 text-white' }
        : { label: '连载中', tone: 'bg-surface-warning-solid/90 text-white' };

  return (
    <div
      style={
        deferRender ? { contentVisibility: 'auto', containIntrinsicSize: 'auto 256px' } : undefined
      }
      className={cn(
        'group relative flex flex-col rounded-xl border surface-card p-1.5 transition-[box-shadow,border-color] duration-150',
        selected
          ? 'border-border-success ring-2 ring-indicator-good/30 shadow-card-hover'
          : 'border-border-default hover:border-border-strong hover:shadow-card-hover'
      )}
    >
      <div className="relative aspect-[2/3] w-full overflow-hidden rounded-lg bg-surface-subtle">
        <div
          role="button"
          tabIndex={0}
          aria-label={`查看 ${displayTitle} 详情`}
          onClick={() => onOpenDetail(card)}
          onKeyDown={(e) => {
            if (e.key === 'Enter' || e.key === ' ') {
              e.preventDefault();
              onOpenDetail(card);
            }
          }}
          className="h-full w-full cursor-pointer select-none focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ink-primary"
        >
          {posterSrc && !imgFailed ? (
            <img
              src={posterSrc}
              alt={displayTitle}
              loading="lazy"
              decoding="async"
              onError={() => setImgFailed(true)}
              className="h-full w-full object-cover"
            />
          ) : (
            <div className="flex h-full w-full flex-col items-center justify-center gap-1.5 bg-surface-subtle p-3 text-center text-ink-muted">
              <Clapperboard className="w-6 h-6 opacity-60" aria-hidden="true" />
              <span className="line-clamp-3 text-[11px] font-medium leading-snug text-ink-secondary">
                {displayTitle}
              </span>
            </div>
          )}

          <div className="pointer-events-none absolute inset-x-0 bottom-0 h-20 bg-gradient-to-t from-black/80 via-black/40 to-transparent" />

          <span
            className={cn(
              'absolute left-1.5 top-1.5 inline-flex items-center gap-0.5 rounded-md px-1.5 py-0.5 text-[10px] font-semibold shadow-sm backdrop-blur-sm',
              statusBadge.tone
            )}
          >
            {card.ready_for_archive && <CheckCircle2 className="w-2.5 h-2.5" aria-hidden="true" />}
            {statusBadge.label}
          </span>

          <div className="absolute inset-x-2 bottom-1.5 text-white">
            <div className="line-clamp-2 text-xs font-semibold leading-tight drop-shadow-sm">
              {displayTitle}
            </div>
            <div className="mt-0.5 flex items-center justify-between gap-1.5 text-[10px] text-white/85 tabular-nums">
              <span>{card.year ?? '未知年份'}</span>
              {card.media_kind !== 'movie' && (
                <span>
                  {safePresent}/{safeExpected || '?'} 集
                </span>
              )}
            </div>
          </div>
        </div>

        <button
          type="button"
          aria-pressed={selected}
          aria-label={selected ? `取消选择 ${displayTitle}` : `选择 ${displayTitle}`}
          onClick={() => onToggleSelect(card.folder_id)}
          className={cn(
            'absolute right-1.5 top-1.5 z-10 flex h-6 w-6 items-center justify-center rounded-full border transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-white focus-visible:ring-offset-1 focus-visible:ring-offset-black/40',
            selected
              ? 'border-border-success bg-indicator-good text-white shadow-sm'
              : 'border-white/55 bg-surface-scrim/45 dark:bg-surface-scrim/65 text-transparent hover:bg-surface-scrim/70 hover:border-white'
          )}
        >
          <Check className="w-3.5 h-3.5" aria-hidden="true" />
        </button>
      </div>

      <div className="mt-1.5 px-0.5 space-y-1">
        <div
          role="progressbar"
          aria-valuenow={progressPct}
          aria-valuemin={0}
          aria-valuemax={100}
          aria-label={`${displayTitle} 入库进度`}
          className="h-1 w-full overflow-hidden rounded-full bg-surface-subtle"
        >
          <div
            className={cn(
              'h-full rounded-full transition-[width] duration-300',
              card.ready_for_archive ? 'bg-indicator-good' : 'bg-ink-primary/45'
            )}
            style={{ width: `${progressPct}%` }}
          />
        </div>
        <div className="flex items-center justify-between gap-1 text-[10.5px] text-ink-muted">
          <span className="inline-flex items-center gap-1 truncate" title={card.grouping_label}>
            <Layers className="w-2.5 h-2.5 shrink-0" aria-hidden="true" />
            <span className="truncate tabular-nums">
              {card.season_count > 0 ? `${card.season_count}季·` : ''}
              {card.version_count > 0 ? `${card.version_count}组` : `${card.total_video_files}件`}
            </span>
          </span>
          <button
            type="button"
            onClick={() => onOpenDetail(card)}
            className="shrink-0 rounded px-0.5 font-medium text-ink-secondary hover:text-ink-primary transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
          >
            详情与迁移
          </button>
        </div>
      </div>
    </div>
  );
}
