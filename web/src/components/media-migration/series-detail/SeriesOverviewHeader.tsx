import { useId } from 'react';
import { Clapperboard, ExternalLink, Layers, Loader2, RefreshCw } from 'lucide-react';
import type { MediaCatalogEntryDetail } from '../../../types/mediaCatalog';
import { cn } from '../cn';

export interface SeriesOverviewHeaderProps {
  detail: MediaCatalogEntryDetail;
  isMovie: boolean;
  currentSeasonEnded?: boolean;
  detailPosterSrc: string;
  posterFailed: boolean;
  loading: boolean;
  savingGrouping: boolean;
  selectedGroupingValue: string;
  onPosterError: () => void;
  onRefresh: () => void;
  onGroupingChange: (value: string) => void;
}

export function SeriesOverviewHeader({
  detail,
  isMovie,
  currentSeasonEnded = false,
  detailPosterSrc,
  posterFailed,
  loading,
  savingGrouping,
  selectedGroupingValue,
  onPosterError,
  onRefresh,
  onGroupingChange,
}: SeriesOverviewHeaderProps) {
  const groupingSelectId = useId();
  const isCompletedBadge =
    !isMovie && (detail.card.series_ended || currentSeasonEnded || detail.card.any_season_ended);
  const statusBadgeLabel = isMovie
    ? '电影'
    : detail.card.series_ended
      ? '全剧已完结'
      : currentSeasonEnded
        ? '本季已完结'
        : detail.card.any_season_ended
          ? '有季完结'
          : detail.card.status || '连载中';

  return (
    <div className="flex flex-col sm:flex-row gap-4 rounded-xl border border-border-default bg-surface-subtle/50 p-3.5">
      <div className="w-24 sm:w-28 shrink-0 aspect-[2/3] overflow-hidden rounded-lg bg-surface-subtle border border-border-subtle">
        {detailPosterSrc && !posterFailed ? (
          <img
            src={detailPosterSrc}
            alt={detail.card.title}
            decoding="async"
            onError={onPosterError}
            className="h-full w-full object-cover"
          />
        ) : (
          <div className="flex h-full w-full items-center justify-center bg-surface-subtle text-ink-muted">
            <Clapperboard className="w-6 h-6" aria-hidden="true" />
          </div>
        )}
      </div>

      <div className="min-w-0 flex-1 space-y-2.5">
        <div className="flex flex-wrap items-center gap-2">
          <span
            className={cn(
              'inline-flex items-center gap-1 rounded-md border px-2 py-0.5 text-xs font-semibold',
              isMovie
                ? 'border-border-badge bg-surface-badge text-ink-badge'
                : isCompletedBadge
                  ? 'border-border-success bg-surface-success text-ink-success'
                  : 'border-border-warning bg-surface-warning text-ink-warning'
            )}
          >
            {statusBadgeLabel}
          </span>
          {detail.card.year && (
            <span className="rounded-md bg-surface-badge border border-border-badge px-2 py-0.5 text-xs text-ink-badge tabular-nums">
              {detail.card.year}
            </span>
          )}
          {detail.card.tmdb_id && (
            <a
              href={`https://www.themoviedb.org/${detail.card.media_kind === 'movie' ? 'movie' : 'tv'}/${detail.card.tmdb_id}`}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1 rounded-md bg-surface-card border border-border-default px-2 py-0.5 text-xs text-ink-secondary hover:text-ink-primary"
            >
              TMDB #{detail.card.tmdb_id}
              <ExternalLink className="w-3 h-3" aria-hidden="true" />
            </a>
          )}
          {detail.card.bangumi_id && (
            <a
              href={`https://bgm.tv/subject/${detail.card.bangumi_id}`}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex items-center gap-1 rounded-md bg-surface-card border border-border-default px-2 py-0.5 text-xs text-ink-secondary hover:text-ink-primary"
            >
              Bangumi #{detail.card.bangumi_id}
              <ExternalLink className="w-3 h-3" aria-hidden="true" />
            </a>
          )}
          <button
            type="button"
            onClick={onRefresh}
            disabled={loading}
            aria-busy={loading || undefined}
            title="仅向 TMDB / Bangumi 重新查询官方剧集与完结状态，不会刷新 Emby 媒体库"
            className="ml-auto inline-flex items-center gap-1 rounded-lg border border-border-default bg-surface-card px-2.5 py-1 text-xs text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
          >
            <RefreshCw className={cn('w-3 h-3', loading && 'animate-spin')} aria-hidden="true" />
            刷新官方数据
          </button>
        </div>

        {detail.overview && (
          <p className="line-clamp-3 text-xs leading-relaxed text-ink-secondary">
            {detail.overview}
          </p>
        )}

        {!isMovie && (
          <div className="flex flex-wrap items-center gap-2 pt-1">
            <label
              htmlFor={groupingSelectId}
              className="text-xs font-medium text-ink-muted flex items-center gap-1.5"
            >
              <Layers className="w-3.5 h-3.5" aria-hidden="true" />
              集数编集基准:
            </label>
            <select
              id={groupingSelectId}
              aria-label="集数编集基准"
              value={selectedGroupingValue}
              disabled={savingGrouping}
              onChange={(e) => onGroupingChange(e.target.value)}
              className="rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1 text-xs text-ink-primary disabled:opacity-50"
            >
              <option value="auto">自动识别（当前：{detail.card.grouping_label}）</option>
              <option value="tmdb_default">TMDB 默认季</option>
              {(Array.isArray(detail.available_episode_groups)
                ? detail.available_episode_groups
                : []
              ).map((g) => (
                <option key={g.id} value={`eg:${g.id}`}>
                  TMDB 剧集组：{g.name}（{g.group_count} 组 / {g.episode_count} 集）
                </option>
              ))}
              {detail.bangumi_enabled && <option value="bangumi">Bangumi 番剧</option>}
            </select>
            {savingGrouping && (
              <span
                role="status"
                aria-live="polite"
                className="inline-flex items-center text-ink-success"
              >
                <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
                <span className="sr-only">正在保存编集方式</span>
              </span>
            )}
          </div>
        )}
      </div>
    </div>
  );
}
