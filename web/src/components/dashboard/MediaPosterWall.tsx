import { useState } from 'react';
import { ExternalLink, Film, Star } from 'lucide-react';
import type { DashboardMediaResp, ModuleTabKey } from '../../types';
import { Panel, Skeleton, btnSecondaryCls } from '../UiPrimitives';
import { filterVisibleWall } from './dashboardHelpers';

interface MediaPosterWallProps {
  mediaData: DashboardMediaResp | null;
  loadingMedia: boolean;
  allLibraries: string[];
  onNavigate: (tab: ModuleTabKey) => void;
}

export function MediaPosterWall({
  mediaData,
  loadingMedia,
  allLibraries,
  onNavigate,
}: MediaPosterWallProps) {
  const [selectedLib, setSelectedLib] = useState<string>('ALL');
  const [wallExpanded, setWallExpanded] = useState(false);
  const [posterErrIds, setPosterErrIds] = useState<Record<string, boolean>>({});

  const visibleWall = filterVisibleWall(mediaData, selectedLib);

  return (
    <Panel
      title={
        <span className="inline-flex items-center gap-2">
          <Film className="h-4 w-4 text-blue-600 dark:text-blue-400" />
          <span>媒体库海报墙（最新入库）</span>
          {mediaData?.emby_connected && (
            <span className="rounded-full bg-surface-badge border border-border-badge/70 px-2 py-0.5 font-mono text-[11px] font-normal text-ink-badge">
              {visibleWall.length}
            </span>
          )}
        </span>
      }
      right={
        <div className="flex flex-wrap items-center gap-1.5">
          {allLibraries.length > 1 && (
            <>
              <button
                type="button"
                onClick={() => setSelectedLib('ALL')}
                className={`inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                  selectedLib === 'ALL'
                    ? 'bg-blue-600 text-white'
                    : 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 hover:bg-slate-200 dark:hover:bg-zinc-700'
                }`}
              >
                全部
              </button>
              {allLibraries.map((lib) => (
                <button
                  key={lib}
                  type="button"
                  onClick={() => setSelectedLib(lib)}
                  className={`inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md px-2.5 py-1 text-xs font-medium transition-colors ${
                    selectedLib === lib
                      ? 'bg-blue-600 text-white'
                      : 'bg-slate-100 dark:bg-zinc-800 text-slate-600 dark:text-zinc-300 hover:bg-slate-200 dark:hover:bg-zinc-700'
                  }`}
                >
                  {lib}
                </button>
              ))}
            </>
          )}
          {visibleWall.length > 8 && (
            <button
              type="button"
              onClick={() => setWallExpanded((v) => !v)}
              className="inline-flex items-center justify-center min-h-[44px] min-w-[44px] lg:min-h-6 lg:min-w-6 rounded-md border border-slate-200 dark:border-zinc-700 bg-white dark:bg-zinc-900 px-2.5 py-1 text-xs font-medium text-slate-600 dark:text-zinc-300 hover:bg-slate-50 dark:hover:bg-zinc-800 transition-colors"
            >
              {wallExpanded ? '收起为单行' : `展开全部 (${visibleWall.length})`}
            </button>
          )}
          {mediaData?.emby_summaries?.[0]?.public_host && (
            <a
              href={mediaData.emby_summaries[0].public_host}
              target="_blank"
              rel="noreferrer"
              className="ml-1 inline-flex items-center gap-1 text-xs font-medium text-blue-600 dark:text-blue-400 hover:underline"
            >
              <span>打开 Emby</span>
              <ExternalLink className="h-3.5 w-3.5" />
            </a>
          )}
        </div>
      }
    >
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
        <div className="py-8 text-center space-y-2">
          <div className="text-sm text-ink-muted">暂未连接到 Emby 媒体服务器</div>
          <button type="button" onClick={() => onNavigate('emby')} className={btnSecondaryCls}>
            前往配置 Emby
          </button>
        </div>
      ) : visibleWall.length === 0 ? (
        <div className="py-8 text-center text-sm text-ink-muted">该媒体库暂无入库项目</div>
      ) : (
        <div
          className={
            wallExpanded
              ? 'grid grid-cols-3 sm:grid-cols-5 md:grid-cols-6 lg:grid-cols-8 xl:grid-cols-10 gap-3.5'
              : 'flex gap-3.5 overflow-x-auto pb-1.5'
          }
        >
          {visibleWall.map((item) => {
            const posterSrc = item.poster_url || undefined;
            const imgBroken = posterErrIds[item.item_id];
            return (
              <a
                key={`${item.server_id}-${item.item_id}`}
                href={item.emby_web_url || '#'}
                target="_blank"
                rel="noreferrer"
                className={`group block space-y-1.5 rounded-lg focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500 focus-visible:ring-offset-2 dark:focus-visible:ring-offset-zinc-900 ${
                  wallExpanded ? 'min-w-0' : 'w-[116px] shrink-0'
                }`}
              >
                <div className="relative aspect-[2/3] w-full overflow-hidden rounded-lg border border-slate-200/80 dark:border-zinc-800 bg-slate-100 dark:bg-zinc-800/80 shadow-card group-hover:shadow-card-hover group-hover:border-blue-400/60 dark:group-hover:border-blue-500/50 transition-all duration-200">
                  {posterSrc && !imgBroken ? (
                    <img
                      src={posterSrc}
                      alt={item.name}
                      loading="lazy"
                      onError={() => setPosterErrIds((prev) => ({ ...prev, [item.item_id]: true }))}
                      className="h-full w-full object-cover transition-transform duration-300 group-hover:scale-105"
                    />
                  ) : (
                    <div className="h-full w-full flex flex-col items-center justify-center p-2.5 text-center bg-gradient-to-br from-slate-100 to-slate-200 dark:from-zinc-800 dark:to-zinc-900">
                      <Film className="h-6 w-6 text-ink-muted mb-1.5" />
                      <span className="text-[11px] font-medium text-ink-muted line-clamp-3">
                        {item.name}
                      </span>
                    </div>
                  )}

                  {item.rating && item.rating > 0 ? (
                    <span className="absolute top-1 left-1 inline-flex items-center gap-0.5 rounded bg-black/75 backdrop-blur-sm px-1.5 py-0.5 font-mono text-[10px] font-semibold text-amber-300">
                      <Star className="h-2.5 w-2.5 fill-amber-300 text-amber-300" />
                      {item.rating.toFixed(1)}
                    </span>
                  ) : null}

                  {item.child_count && item.child_count > 0 ? (
                    <span className="absolute top-1 right-1 rounded bg-blue-600/90 backdrop-blur-sm px-1 py-0.5 font-mono text-[10px] font-medium text-white">
                      {item.child_count}集
                    </span>
                  ) : null}

                  {item.library_name && (
                    <div className="absolute inset-x-0 bottom-0 bg-gradient-to-t from-black/75 via-black/25 to-transparent px-1.5 pt-4 pb-1">
                      <span className="text-[10px] text-white/90 truncate block">
                        {item.library_name}
                      </span>
                    </div>
                  )}
                </div>

                <div className="space-y-0.5 px-0.5">
                  <div
                    className="text-xs font-medium leading-snug text-slate-800 dark:text-zinc-100 truncate group-hover:text-blue-600 dark:group-hover:text-blue-400 transition-colors"
                    title={item.name}
                  >
                    {item.name}
                  </div>
                  <div className="text-[11px] text-ink-muted font-mono flex items-center justify-between">
                    <span>{item.year || '-'}</span>
                    <span>{item.item_type === 'Movie' ? '电影' : '剧集'}</span>
                  </div>
                </div>
              </a>
            );
          })}
        </div>
      )}
    </Panel>
  );
}
