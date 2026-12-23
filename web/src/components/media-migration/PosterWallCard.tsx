import { useEffect, useState } from 'react';
import { Check, CheckCircle2, Clapperboard, Layers } from 'lucide-react';
import type { MediaCatalogCard } from '../../types/mediaCatalog';
import { cn } from './cn';

interface PosterWallCardProps {
  card: MediaCatalogCard;
  selected: boolean;
  posterBust?: number;
  onToggleSelect: (folderId: string) => void;
  onOpenDetail: (card: MediaCatalogCard) => void;
}

export function PosterWallCard({
  card,
  selected,
  posterBust,
  onToggleSelect,
  onOpenDetail,
}: PosterWallCardProps) {
  const [imgFailed, setImgFailed] = useState(false);
  const posterSrc = card.poster_url
    ? posterBust
      ? `${card.poster_url}${card.poster_url.includes('?') ? '&' : '?'}_v=${posterBust}`
      : card.poster_url
    : '';

  useEffect(() => {
    setImgFailed(false);
  }, [posterSrc]);
  const progressPct =
    card.expected_episodes > 0
      ? Math.min(100, Math.round((card.present_episodes / card.expected_episodes) * 100))
      : card.media_kind === 'movie'
        ? 100
        : 0;

  const statusBadge = card.series_ended
    ? { label: '全剧已完结', tone: 'bg-emerald-500/90 text-white' }
    : card.any_season_ended
      ? { label: '有季已完结', tone: 'bg-teal-600/90 text-white' }
      : card.media_kind === 'movie'
        ? { label: '电影', tone: 'bg-slate-700/85 text-white' }
        : { label: '连载中', tone: 'bg-amber-500/90 text-white' };

  return (
    <div
      className={cn(
        'group relative flex flex-col rounded-2xl border bg-surface-card p-2 transition-[transform,box-shadow,border-color] duration-200 ease-[var(--ease-spring)] motion-reduce:transition-none',
        selected
          ? 'border-emerald-500 ring-2 ring-emerald-500/25 shadow-md'
          : 'border-border-default hover:-translate-y-0.5 hover:border-border-strong hover:shadow-md'
      )}
    >
      <div
        role="button"
        tabIndex={0}
        onClick={() => onOpenDetail(card)}
        onKeyDown={(e) => {
          if (e.key === 'Enter' || e.key === ' ') {
            e.preventDefault();
            onOpenDetail(card);
          }
        }}
        className="relative aspect-[2/3] w-full overflow-hidden rounded-xl bg-surface-subtle cursor-pointer select-none focus:outline-none focus-visible:ring-2 focus-visible:ring-emerald-500"
      >
        {posterSrc && !imgFailed ? (
          <img
            src={posterSrc}
            alt={card.title}
            loading="lazy"
            onError={() => setImgFailed(true)}
            className="h-full w-full object-cover transition-transform duration-300 ease-[var(--ease-out-expo)] group-hover:scale-[1.03] motion-reduce:transform-none"
          />
        ) : (
          <div className="flex h-full w-full flex-col items-center justify-center gap-2 bg-gradient-to-br from-emerald-950/70 via-slate-900/80 to-slate-950/90 p-4 text-center text-white/85">
            <Clapperboard className="w-7 h-7 text-emerald-300/80" />
            <span className="line-clamp-3 text-xs font-medium leading-relaxed">{card.title}</span>
          </div>
        )}

        <div className="pointer-events-none absolute inset-x-0 bottom-0 h-28 bg-gradient-to-t from-black/85 via-black/45 to-transparent" />

        <span
          className={cn(
            'absolute left-2 top-2 inline-flex items-center gap-1 rounded-full px-2 py-0.5 text-[10px] font-semibold shadow-sm backdrop-blur-sm',
            statusBadge.tone
          )}
        >
          {card.ready_for_archive && <CheckCircle2 className="w-2.5 h-2.5" />}
          {statusBadge.label}
        </span>

        <button
          type="button"
          aria-label={selected ? `取消选择 ${card.title}` : `选择 ${card.title}`}
          onClick={(e) => {
            e.stopPropagation();
            onToggleSelect(card.folder_id);
          }}
          className={cn(
            'absolute right-2 top-2 flex h-6 w-6 items-center justify-center rounded-full border transition-colors',
            selected
              ? 'border-emerald-400 bg-indicator-good text-white shadow-sm'
              : 'border-white/50 bg-surface-scrim/45 dark:bg-surface-scrim/65 text-transparent hover:bg-surface-scrim/70 hover:border-white'
          )}
        >
          <Check className="w-3.5 h-3.5" />
        </button>

        <div className="absolute inset-x-2.5 bottom-2.5 text-white">
          <div className="line-clamp-2 text-[13px] font-semibold leading-snug drop-shadow-sm">
            {card.title}
          </div>
          <div className="mt-1 flex items-center justify-between gap-2 text-[11px] text-white/80 tabular-nums">
            <span>{card.year ?? '未知年份'}</span>
            {card.media_kind !== 'movie' && (
              <span>
                {card.present_episodes}/{card.expected_episodes || '?'} 集
              </span>
            )}
          </div>
        </div>
      </div>

      <div className="mt-2 px-0.5 space-y-1.5">
        <div className="h-1.5 w-full overflow-hidden rounded-full bg-surface-subtle">
          <div
            className={cn(
              'h-full rounded-full transition-[width] duration-300',
              card.ready_for_archive ? 'bg-indicator-good' : 'bg-sky-500/85 dark:bg-sky-400/85'
            )}
            style={{ width: `${progressPct}%` }}
          />
        </div>
        <div className="flex items-center justify-between gap-1 text-[11px] text-ink-muted">
          <span className="inline-flex items-center gap-1 truncate" title={card.grouping_label}>
            <Layers className="w-3 h-3 shrink-0" />
            <span className="truncate">
              {card.season_count > 0 ? `${card.season_count} 季 · ` : ''}
              {card.version_count > 0
                ? `${card.version_count} 组`
                : `${card.total_video_files} 文件`}
            </span>
          </span>
          <button
            type="button"
            onClick={() => onOpenDetail(card)}
            className="shrink-0 font-medium text-ink-success hover:underline"
          >
            详情与迁移
          </button>
        </div>
      </div>
    </div>
  );
}
