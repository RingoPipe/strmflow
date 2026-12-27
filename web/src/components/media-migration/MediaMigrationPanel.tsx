import { memo, useEffect, useId, useMemo, useRef, useState } from 'react';
import {
  ArrowRightLeft,
  CheckSquare,
  Clapperboard,
  Loader2,
  RefreshCw,
  Search,
  Square,
} from 'lucide-react';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import {
  ensureMediaMigrationTasks,
  invalidateMediaTaskCache,
  loadMediaCatalog,
  type MediaMigrationStatusFilter,
  pollMediaCatalog,
  selectMediaDstTask,
  selectMediaSrcTask,
  setMediaFilter,
  setMediaSearch,
  setMediaSubTab,
  setPosterWallDensity,
  useMediaCatalogStore,
} from '../../stores/mediaCatalogStore';
import { notify } from '../../stores/toastStore';
import { PageHeader } from '../ui/PageHeader';
import { UnderlineTabs } from '../ui/UnderlineTabs';
import { MigrationRulesTab } from './MigrationRulesTab';
import { PosterWallCard } from './PosterWallCard';
import { SeriesDetailDrawer } from './SeriesDetailDrawer';
import type { MediaCatalogCard } from '../../types/mediaCatalog';
import { cn } from './cn';

const FILTER_OPTIONS: { key: MediaMigrationStatusFilter; label: string }[] = [
  { key: 'all', label: '全部条目' },
  { key: 'ready', label: '可归档完结' },
  { key: 'season_ended', label: '本季完结' },
  { key: 'series_ended', label: '全剧完结' },
  { key: 'airing', label: '连载中' },
];

export const MediaMigrationPanel = memo(function MediaMigrationPanel() {
  const store = useMediaCatalogStore();
  const {
    tasks,
    subTab,
    srcTaskId,
    dstTaskId,
    filter,
    density,
    search,
    catalogByTaskId,
    loadingTaskId,
    posterBust,
  } = store;

  const catalog = srcTaskId ? (catalogByTaskId[srcTaskId] ?? null) : null;
  const catalogItems = useMemo(() => catalog?.items ?? [], [catalog?.items]);
  const loading = Boolean(srcTaskId && loadingTaskId === srcTaskId);

  const srcSelectId = useId();
  const dstSelectId = useId();
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [batchMigrating, setBatchMigrating] = useState(false);
  const [detailCard, setDetailCard] = useState<MediaCatalogCard | null>(null);
  const [enrichPollStalled, setEnrichPollStalled] = useState(false);
  const [enrichPollTick, setEnrichPollTick] = useState(0);
  const mountedRef = useRef(true);
  const batchMigratingRef = useRef(false);
  const activeSrcTaskIdRef = useRef(srcTaskId);
  const enrichPollCountRef = useRef(0);
  const enrichStagnantCountRef = useRef(0);
  const lastPendingCountRef = useRef<number | null>(null);

  useEffect(() => {
    activeSrcTaskIdRef.current = srcTaskId;
  }, [srcTaskId]);

  useEffect(() => {
    mountedRef.current = true;
    void ensureMediaMigrationTasks(false);
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    setSelectedIds([]);
    setDetailCard(null);
    setEnrichPollStalled(false);
    enrichPollCountRef.current = 0;
    enrichStagnantCountRef.current = 0;
    lastPendingCountRef.current = null;
  }, [srcTaskId]);

  const isEnriching = Boolean(catalog?.enriching);
  const pendingEnrichCount = catalog?.pending_enrich_count ?? 0;

  useEffect(() => {
    if (!isEnriching) {
      enrichPollCountRef.current = 0;
      enrichStagnantCountRef.current = 0;
      lastPendingCountRef.current = null;
      setEnrichPollStalled(false);
      return;
    }
    if (subTab !== 'wall' || !srcTaskId || loading || enrichPollStalled) {
      return;
    }
    if (enrichPollCountRef.current >= 20) {
      setEnrichPollStalled(true);
      return;
    }
    const taskIdAtSchedule = srcTaskId;
    const prevPendingAtSchedule = pendingEnrichCount;
    const timer = window.setTimeout(() => {
      if (!mountedRef.current || activeSrcTaskIdRef.current !== taskIdAtSchedule) {
        return;
      }
      enrichPollCountRef.current += 1;
      void pollMediaCatalog(taskIdAtSchedule).then((resp) => {
        if (!mountedRef.current || activeSrcTaskIdRef.current !== taskIdAtSchedule) {
          return;
        }
        if (!resp || !resp.enriching) {
          return;
        }
        const nextPending = resp.pending_enrich_count ?? 0;
        if (
          lastPendingCountRef.current !== null &&
          nextPending >= lastPendingCountRef.current &&
          nextPending >= prevPendingAtSchedule
        ) {
          enrichStagnantCountRef.current += 1;
          if (enrichStagnantCountRef.current >= 5) {
            setEnrichPollStalled(true);
          }
        } else {
          enrichStagnantCountRef.current = 0;
        }
        lastPendingCountRef.current = nextPending;
        setEnrichPollTick((t) => t + 1);
      });
    }, 3000);
    return () => {
      window.clearTimeout(timer);
    };
  }, [
    isEnriching,
    pendingEnrichCount,
    enrichPollTick,
    subTab,
    srcTaskId,
    loading,
    enrichPollStalled,
  ]);

  useEffect(() => {
    if (!catalog) return;
    const validIds = new Set(catalogItems.map((it) => it.folder_id));
    setSelectedIds((prev) => {
      if (prev.length === 0) return prev;
      const next = prev.filter((id) => validIds.has(id));
      return next.length === prev.length ? prev : next;
    });
  }, [catalog, catalogItems]);

  const filteredItems = useMemo(() => {
    const q = search.trim().toLowerCase();
    return catalogItems.filter((item) => {
      if (filter === 'ready' && !item.ready_for_archive) return false;
      if (filter === 'season_ended' && !item.any_season_ended) return false;
      if (filter === 'series_ended' && !item.series_ended) return false;
      if (filter === 'airing' && (item.series_ended || item.media_kind === 'movie')) return false;
      if (
        q &&
        !item.title.toLowerCase().includes(q) &&
        !item.original_title.toLowerCase().includes(q) &&
        !item.folder_name.toLowerCase().includes(q)
      ) {
        return false;
      }
      return true;
    });
  }, [catalogItems, filter, search]);

  const toggleSelect = (folderId: string) => {
    setSelectedIds((prev) =>
      prev.includes(folderId) ? prev.filter((id) => id !== folderId) : [...prev, folderId]
    );
  };

  const allFilteredSelected =
    filteredItems.length > 0 && filteredItems.every((it) => selectedIds.includes(it.folder_id));

  const toggleSelectAllFiltered = () => {
    const allFilteredIds = filteredItems.map((it) => it.folder_id);
    if (allFilteredSelected) {
      setSelectedIds((prev) => prev.filter((id) => !allFilteredIds.includes(id)));
    } else {
      setSelectedIds((prev) => Array.from(new Set([...prev, ...allFilteredIds])));
    }
  };

  const handleBatchMigrate = async () => {
    if (batchMigratingRef.current) return;
    if (!srcTaskId || !dstTaskId || selectedIds.length === 0) {
      notify('error', '请先选择目标同步任务与待迁移条目');
      return;
    }
    if (srcTaskId === dstTaskId) {
      notify('error', '目标同步任务不能与源任务相同');
      return;
    }
    const reqSrcTaskId = srcTaskId;
    const reqDstTaskId = dstTaskId;
    const reqFolderIds = [...selectedIds];
    batchMigratingRef.current = true;
    setBatchMigrating(true);
    try {
      const resp = await mediaCatalogApi.migrate({
        src_task_id: reqSrcTaskId,
        dst_task_id: reqDstTaskId,
        conflict_policy: 'skip_existing',
        refresh_emby: true,
        refresh_rclone: true,
        items: reqFolderIds.map((folder_id) => ({
          folder_id,
          granularity: 'series',
        })),
      });
      if (resp.errors.length > 0) {
        notify('error', `批量迁移完成，有 ${resp.errors.length} 项警告：${resp.errors[0]}`);
      } else {
        notify(
          'success',
          `批量迁移成功：${resp.migrated_items} 部条目，无损搬移 ${resp.moved_meta_files} 个元数据，重建 ${resp.regenerated_strms} 个 STRM`
        );
      }
      invalidateMediaTaskCache(reqSrcTaskId);
      invalidateMediaTaskCache(reqDstTaskId);
      if (!mountedRef.current || activeSrcTaskIdRef.current !== reqSrcTaskId) {
        return;
      }
      setSelectedIds([]);
      await loadMediaCatalog(reqSrcTaskId, true);
    } catch (err) {
      if (mountedRef.current) {
        notify('error', err instanceof Error ? err.message : '批量迁移失败');
      }
    } finally {
      batchMigratingRef.current = false;
      if (mountedRef.current) {
        setBatchMigrating(false);
      }
    }
  };

  return (
    <div className="space-y-4 min-w-0 w-full max-w-full pb-20">
      <PageHeader
        title="媒体迁移"
        description="基于本地多版本分桶与 TMDB 剧集组/Bangumi 官方基准的海报墙视图，支持整部、单季或单一版本无损归档与自动规则"
      />

      <UnderlineTabs
        ariaLabel="媒体迁移视图切换"
        active={subTab}
        onChange={setMediaSubTab}
        tabs={[
          { key: 'wall', label: '海报墙迁移' },
          { key: 'rules', label: '自动归档规则' },
        ]}
      />

      {subTab === 'wall' ? (
        <div className="space-y-4">
          <div className="rounded-xl border border-border-default surface-card p-3 space-y-2.5">
            <div className="flex flex-wrap items-center gap-2.5">
              <div className="flex items-center gap-2 text-xs">
                <label htmlFor={srcSelectId} className="text-ink-muted shrink-0">
                  源任务
                </label>
                <select
                  id={srcSelectId}
                  aria-label="选择源同步任务"
                  value={srcTaskId}
                  disabled={tasks.length === 0}
                  onChange={(e) => selectMediaSrcTask(e.target.value)}
                  className="rounded-lg border border-control-border hover:border-control-border-hover bg-surface-subtle px-2.5 py-1.5 text-xs font-medium text-ink-primary disabled:opacity-50"
                >
                  {tasks.length === 0 ? (
                    <option value="">暂无可用同步任务</option>
                  ) : (
                    tasks.map((t) => (
                      <option key={t.id} value={t.id}>
                        {t.name}
                      </option>
                    ))
                  )}
                </select>
              </div>

              <div className="flex items-center gap-2 text-xs">
                <label htmlFor={dstSelectId} className="text-ink-muted shrink-0">
                  默认归档目标
                </label>
                <select
                  id={dstSelectId}
                  aria-label="选择目标同步任务"
                  value={dstTaskId}
                  disabled={tasks.length === 0}
                  onChange={(e) => selectMediaDstTask(e.target.value)}
                  className="rounded-lg border border-control-border hover:border-control-border-hover bg-surface-subtle px-2.5 py-1.5 text-xs font-medium text-ink-primary disabled:opacity-50"
                >
                  <option value="">请选择目标任务...</option>
                  {tasks
                    .filter((t) => t.id !== srcTaskId)
                    .map((t) => (
                      <option key={t.id} value={t.id}>
                        {t.name}
                      </option>
                    ))}
                </select>
              </div>

              <div className="relative flex-1 min-w-[180px] max-w-xs">
                <Search
                  className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-ink-muted"
                  aria-hidden="true"
                />
                <input
                  type="search"
                  aria-label="搜索媒体条目"
                  value={search}
                  onChange={(e) => setMediaSearch(e.target.value)}
                  placeholder="搜索剧名 / 原名 / 目录..."
                  className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-subtle pl-8 pr-3 py-1.5 text-xs text-ink-primary"
                />
              </div>

              <div className="ml-auto flex items-center gap-2">
                <div
                  role="group"
                  aria-label="海报墙密度"
                  className="inline-flex rounded-lg border border-border-default bg-surface-subtle p-0.5 text-[11px]"
                >
                  <button
                    type="button"
                    aria-pressed={density === 'compact'}
                    onClick={() => setPosterWallDensity('compact')}
                    className={cn(
                      'rounded-md px-2 py-1 font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary',
                      density === 'compact'
                        ? 'bg-surface-accent text-ink-accent'
                        : 'text-ink-secondary hover:text-ink-primary'
                    )}
                  >
                    紧凑
                  </button>
                  <button
                    type="button"
                    aria-pressed={density === 'comfortable'}
                    onClick={() => setPosterWallDensity('comfortable')}
                    className={cn(
                      'rounded-md px-2 py-1 font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary',
                      density === 'comfortable'
                        ? 'bg-surface-accent text-ink-accent'
                        : 'text-ink-secondary hover:text-ink-primary'
                    )}
                  >
                    标准
                  </button>
                </div>

                <button
                  type="button"
                  disabled={!srcTaskId || loading}
                  aria-busy={loading || undefined}
                  onClick={() => {
                    setEnrichPollStalled(false);
                    enrichPollCountRef.current = 0;
                    enrichStagnantCountRef.current = 0;
                    lastPendingCountRef.current = null;
                    void loadMediaCatalog(srcTaskId, true);
                  }}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-border-default bg-surface-card px-3 py-1.5 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
                >
                  <RefreshCw
                    className={cn('w-3.5 h-3.5', loading && 'animate-spin')}
                    aria-hidden="true"
                  />
                  刷新数据
                </button>
              </div>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-subtle">
              <div
                role="group"
                aria-label="状态筛选"
                className="flex flex-wrap items-center gap-1.5"
              >
                {FILTER_OPTIONS.map((opt) => (
                  <button
                    key={opt.key}
                    type="button"
                    aria-pressed={filter === opt.key}
                    onClick={() => setMediaFilter(opt.key)}
                    className={cn(
                      'rounded-lg px-2.5 py-1 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary',
                      filter === opt.key
                        ? 'bg-surface-accent text-ink-accent'
                        : 'bg-surface-subtle text-ink-secondary hover:text-ink-primary'
                    )}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>

              <div className="flex flex-wrap items-center gap-2 text-[11px] text-ink-muted">
                {catalog?.enriching && !enrichPollStalled && (
                  <span
                    role="status"
                    aria-live="polite"
                    className="inline-flex items-center gap-1 rounded-md border border-border-warning bg-surface-warning px-2 py-0.5 text-ink-warning tabular-nums"
                  >
                    <Loader2 className="w-3 h-3 animate-spin" aria-hidden="true" />
                    后台补全官方数据中
                    {catalog.pending_enrich_count ? `（${catalog.pending_enrich_count} 项）` : ''}
                  </span>
                )}
                {catalog && (
                  <span className="rounded-md border border-border-badge bg-surface-badge px-2 py-0.5 text-ink-badge">
                    {catalog.has_tmdb_key
                      ? catalog.tmdb_source === 'telegram_fallback'
                        ? 'TMDB 已联动（复用 Telegram Key）'
                        : 'TMDB 已就绪'
                      : catalog.bangumi_enabled
                        ? 'Bangumi 番剧官方基准已启用（配置 TMDB Key 可解锁美剧/剧集组）'
                        : '纯本地多版本模式（配置 TMDB Key 可解锁官方完结基准）'}
                  </span>
                )}
                {filteredItems.length > 0 && (
                  <button
                    type="button"
                    aria-pressed={allFilteredSelected}
                    onClick={toggleSelectAllFiltered}
                    className="inline-flex items-center gap-1 rounded px-1 text-xs font-medium text-ink-secondary hover:text-ink-primary focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
                  >
                    {allFilteredSelected ? (
                      <CheckSquare className="w-3.5 h-3.5 text-ink-success" aria-hidden="true" />
                    ) : (
                      <Square className="w-3.5 h-3.5" aria-hidden="true" />
                    )}
                    全选 ({filteredItems.length})
                  </button>
                )}
              </div>
            </div>
          </div>

          {catalog && (
            <div aria-live="polite" aria-atomic="true" className="sr-only">
              当前共筛选出 {filteredItems.length} 部媒体条目
            </div>
          )}

          {loading && !catalog ? (
            <div
              role="status"
              aria-live="polite"
              className="flex items-center justify-center py-20 text-sm text-ink-muted gap-2.5"
            >
              <Loader2 className="w-5 h-5 animate-spin text-ink-success" aria-hidden="true" />
              正在扫描目录树并聚合多版本进度...
            </div>
          ) : filteredItems.length === 0 ? (
            <div className="rounded-xl border border-dashed border-border-default surface-card p-12 text-center space-y-2">
              <Clapperboard className="w-8 h-8 mx-auto text-ink-muted/70" aria-hidden="true" />
              <div className="text-sm font-medium text-ink-primary">暂无匹配的媒体条目</div>
              <div className="text-xs text-ink-muted">
                可切换上方源同步任务或放宽筛选条件；请确保对应网盘已完成目录树拉取。
              </div>
            </div>
          ) : (
            <div
              className={cn(
                'grid',
                density === 'compact'
                  ? 'grid-cols-[repeat(auto-fill,minmax(136px,1fr))] sm:grid-cols-[repeat(auto-fill,minmax(148px,1fr))] xl:grid-cols-[repeat(auto-fill,minmax(158px,1fr))] gap-2.5'
                  : 'grid-cols-[repeat(auto-fill,minmax(168px,1fr))] sm:grid-cols-[repeat(auto-fill,minmax(184px,1fr))] xl:grid-cols-[repeat(auto-fill,minmax(196px,1fr))] gap-3'
              )}
            >
              {filteredItems.map((card, index) => (
                <PosterWallCard
                  key={card.folder_id}
                  card={card}
                  selected={selectedIds.includes(card.folder_id)}
                  posterBust={posterBust}
                  deferRender={index >= 18}
                  onToggleSelect={toggleSelect}
                  onOpenDetail={(c) => setDetailCard(c)}
                />
              ))}
            </div>
          )}

          {selectedIds.length > 0 && (
            <div
              role="region"
              aria-label="批量迁移操作栏"
              className="fixed bottom-4 left-1/2 z-40 -translate-x-1/2 flex flex-wrap items-center gap-3 rounded-xl border border-border-strong surface-elevated px-4 py-2.5 backdrop-blur-md"
            >
              <span
                aria-live="polite"
                className="text-xs font-semibold text-ink-primary tabular-nums"
              >
                已选中 {selectedIds.length} 部条目
              </span>
              <button
                type="button"
                disabled={batchMigrating}
                onClick={() => setSelectedIds([])}
                className="rounded px-1 text-xs text-ink-muted hover:text-ink-primary disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
              >
                清空
              </button>
              <button
                type="button"
                disabled={batchMigrating || !dstTaskId}
                aria-busy={batchMigrating || undefined}
                onClick={() => void handleBatchMigrate()}
                className="sf-btn-primary inline-flex items-center gap-1.5 rounded-lg border px-3.5 py-1.5 text-xs font-semibold disabled:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ink-primary"
              >
                {batchMigrating ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" aria-hidden="true" />
                ) : (
                  <ArrowRightLeft className="w-3.5 h-3.5" aria-hidden="true" />
                )}
                一键批量无损迁移
              </button>
            </div>
          )}
        </div>
      ) : (
        <MigrationRulesTab tasks={tasks} />
      )}

      <SeriesDetailDrawer
        open={detailCard !== null}
        card={detailCard}
        tasks={tasks}
        defaultDstTaskId={dstTaskId}
        posterBust={posterBust}
        onClose={() => setDetailCard(null)}
        onMigrated={() => {
          invalidateMediaTaskCache(srcTaskId);
          if (dstTaskId) invalidateMediaTaskCache(dstTaskId);
          void loadMediaCatalog(srcTaskId, true);
        }}
      />
    </div>
  );
});
