import { memo, useEffect, useMemo, useState } from 'react';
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
import { tasksApi } from '../../api/tasks';
import { notify } from '../../stores/toastStore';
import { PageHeader } from '../ui/PageHeader';
import { UnderlineTabs } from '../ui/UnderlineTabs';
import { MigrationRulesTab } from './MigrationRulesTab';
import { PosterWallCard } from './PosterWallCard';
import { SeriesDetailDrawer } from './SeriesDetailDrawer';
import type { MediaCatalogCard, MediaCatalogListResp } from '../../types/mediaCatalog';
import type { SyncTask } from '../../types/tasks';
import { cn } from './cn';

type SubTabKey = 'wall' | 'rules';
type StatusFilter = 'all' | 'ready' | 'season_ended' | 'series_ended' | 'airing';

const FILTER_OPTIONS: { key: StatusFilter; label: string }[] = [
  { key: 'all', label: '全部条目' },
  { key: 'ready', label: '可归档完结' },
  { key: 'season_ended', label: '本季完结' },
  { key: 'series_ended', label: '全剧完结' },
  { key: 'airing', label: '连载中' },
];

export const MediaMigrationPanel = memo(function MediaMigrationPanel() {
  const [subTab, setSubTab] = useState<SubTabKey>('wall');
  const [tasks, setTasks] = useState<SyncTask[]>([]);
  const [srcTaskId, setSrcTaskId] = useState('');
  const [dstTaskId, setDstTaskId] = useState('');
  const [catalog, setCatalog] = useState<MediaCatalogListResp | null>(null);
  const [loading, setLoading] = useState(false);
  const [filter, setFilter] = useState<StatusFilter>('all');
  const [search, setSearch] = useState('');
  const [selectedIds, setSelectedIds] = useState<string[]>([]);
  const [batchMigrating, setBatchMigrating] = useState(false);
  const [detailCard, setDetailCard] = useState<MediaCatalogCard | null>(null);
  const [posterBust, setPosterBust] = useState<number>(0);

  useEffect(() => {
    let active = true;
    void tasksApi
      .listTasks()
      .then((list) => {
        if (!active) return;
        setTasks(list);
        if (list.length > 0) {
          setSrcTaskId((prev) => prev || list[0].id);
          if (list.length > 1) {
            setDstTaskId((prev) => prev || list[1].id);
          }
        }
      })
      .catch((err) => {
        if (active) notify('error', err instanceof Error ? err.message : '加载同步任务失败');
      });
    return () => {
      active = false;
    };
  }, []);

  const loadCatalog = async (taskId: string, forceRefresh = false) => {
    if (!taskId) return;
    setLoading(true);
    try {
      const resp = await mediaCatalogApi.listEntries(taskId, forceRefresh);
      setCatalog(resp);
      setSelectedIds([]);
      if (forceRefresh) {
        setPosterBust(Date.now());
      }
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '扫描媒体条目失败');
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    if (srcTaskId) {
      void loadCatalog(srcTaskId, false);
    }
  }, [srcTaskId]);

  const filteredItems = useMemo(() => {
    const raw = catalog?.items ?? [];
    const q = search.trim().toLowerCase();
    return raw.filter((item) => {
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
  }, [catalog, filter, search]);

  const toggleSelect = (folderId: string) => {
    setSelectedIds((prev) =>
      prev.includes(folderId) ? prev.filter((id) => id !== folderId) : [...prev, folderId]
    );
  };

  const toggleSelectAllFiltered = () => {
    const allFilteredIds = filteredItems.map((it) => it.folder_id);
    if (selectedIds.length === allFilteredIds.length && allFilteredIds.length > 0) {
      setSelectedIds([]);
    } else {
      setSelectedIds(allFilteredIds);
    }
  };

  const handleBatchMigrate = async () => {
    if (!srcTaskId || !dstTaskId || selectedIds.length === 0) {
      notify('error', '请先选择目标同步任务与待迁移条目');
      return;
    }
    if (srcTaskId === dstTaskId) {
      notify('error', '目标同步任务不能与源任务相同');
      return;
    }
    setBatchMigrating(true);
    try {
      const resp = await mediaCatalogApi.migrate({
        src_task_id: srcTaskId,
        dst_task_id: dstTaskId,
        conflict_policy: 'skip_existing',
        refresh_emby: true,
        refresh_rclone: true,
        items: selectedIds.map((folder_id) => ({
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
      await loadCatalog(srcTaskId, false);
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '批量迁移失败');
    } finally {
      setBatchMigrating(false);
    }
  };

  return (
    <div className="space-y-5 min-w-0 w-full max-w-full pb-20">
      <PageHeader
        title="媒体迁移"
        description="基于本地多版本分桶与 TMDB 剧集组/Bangumi 官方基准的海报墙视图，支持整部、单季或单一版本无损归档与自动规则"
      />

      <UnderlineTabs
        ariaLabel="媒体迁移视图切换"
        active={subTab}
        onChange={setSubTab}
        tabs={[
          { key: 'wall', label: '海报墙迁移' },
          { key: 'rules', label: '自动归档规则' },
        ]}
      />

      {subTab === 'wall' ? (
        <div className="space-y-4">
          <div className="rounded-2xl border border-border-default bg-surface-card p-3.5 space-y-3">
            <div className="flex flex-wrap items-center gap-2.5">
              <div className="flex items-center gap-2 text-xs">
                <span className="text-ink-muted shrink-0">源任务</span>
                <select
                  aria-label="选择源同步任务"
                  value={srcTaskId}
                  onChange={(e) => setSrcTaskId(e.target.value)}
                  className="rounded-lg border border-control-border hover:border-control-border-hover bg-surface-subtle px-2.5 py-1.5 text-xs font-medium text-ink-primary"
                >
                  {tasks.map((t) => (
                    <option key={t.id} value={t.id}>
                      {t.name}
                    </option>
                  ))}
                </select>
              </div>

              <div className="flex items-center gap-2 text-xs">
                <span className="text-ink-muted shrink-0">默认归档目标</span>
                <select
                  aria-label="选择目标同步任务"
                  value={dstTaskId}
                  onChange={(e) => setDstTaskId(e.target.value)}
                  className="rounded-lg border border-control-border hover:border-control-border-hover bg-surface-subtle px-2.5 py-1.5 text-xs font-medium text-ink-primary"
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
                <Search className="pointer-events-none absolute left-2.5 top-1/2 -translate-y-1/2 w-3.5 h-3.5 text-ink-muted" />
                <input
                  type="search"
                  value={search}
                  onChange={(e) => setSearch(e.target.value)}
                  placeholder="搜索剧名 / 原名 / 目录..."
                  className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-subtle pl-8 pr-3 py-1.5 text-xs text-ink-primary"
                />
              </div>

              <button
                type="button"
                disabled={loading || !srcTaskId}
                onClick={() => void loadCatalog(srcTaskId, true)}
                className="ml-auto inline-flex items-center gap-1.5 rounded-lg border border-border-default bg-surface-card px-3 py-1.5 text-xs font-medium text-ink-secondary hover:bg-surface-hover disabled:opacity-50"
              >
                <RefreshCw className={cn('w-3.5 h-3.5', loading && 'animate-spin')} />
                刷新数据
              </button>
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 pt-2 border-t border-border-subtle">
              <div className="flex flex-wrap items-center gap-1.5">
                {FILTER_OPTIONS.map((opt) => (
                  <button
                    key={opt.key}
                    type="button"
                    onClick={() => setFilter(opt.key)}
                    className={cn(
                      'rounded-full px-3 py-1 text-xs font-medium transition-colors',
                      filter === opt.key
                        ? 'bg-emerald-600 text-white'
                        : 'bg-surface-subtle text-ink-secondary hover:bg-surface-hover'
                    )}
                  >
                    {opt.label}
                  </button>
                ))}
              </div>

              <div className="flex items-center gap-2.5 text-[11px] text-ink-muted">
                {catalog && (
                  <span className="rounded-full border border-border-subtle bg-surface-subtle px-2.5 py-0.5">
                    {catalog.has_tmdb_key
                      ? catalog.tmdb_source === 'telegram_fallback'
                        ? 'TMDB 已联动（复用 Telegram Key）'
                        : 'TMDB 已就绪'
                      : '纯本地多版本模式（配置 TMDB Key 可解锁官方完结基准）'}
                  </span>
                )}
                {filteredItems.length > 0 && (
                  <button
                    type="button"
                    onClick={toggleSelectAllFiltered}
                    className="inline-flex items-center gap-1 text-xs font-medium text-ink-secondary hover:text-ink-primary"
                  >
                    {selectedIds.length === filteredItems.length ? (
                      <CheckSquare className="w-3.5 h-3.5 text-emerald-500" />
                    ) : (
                      <Square className="w-3.5 h-3.5" />
                    )}
                    全选 ({filteredItems.length})
                  </button>
                )}
              </div>
            </div>
          </div>

          {loading && !catalog ? (
            <div className="flex items-center justify-center py-20 text-sm text-ink-muted gap-2.5">
              <Loader2 className="w-5 h-5 animate-spin text-emerald-500" />
              正在扫描目录树并聚合多版本进度...
            </div>
          ) : filteredItems.length === 0 ? (
            <div className="rounded-2xl border border-dashed border-border-default bg-surface-card p-12 text-center space-y-2">
              <Clapperboard className="w-8 h-8 mx-auto text-ink-muted/70" />
              <div className="text-sm font-medium text-ink-primary">暂无匹配的媒体条目</div>
              <div className="text-xs text-ink-muted">
                可切换上方源同步任务或放宽筛选条件；请确保对应网盘已完成目录树拉取。
              </div>
            </div>
          ) : (
            <div className="grid grid-cols-2 sm:grid-cols-3 md:grid-cols-4 xl:grid-cols-5 2xl:grid-cols-6 gap-3.5">
              {filteredItems.map((card) => (
                <PosterWallCard
                  key={card.folder_id}
                  card={card}
                  selected={selectedIds.includes(card.folder_id)}
                  posterBust={posterBust}
                  onToggleSelect={toggleSelect}
                  onOpenDetail={(c) => setDetailCard(c)}
                />
              ))}
            </div>
          )}

          {selectedIds.length > 0 && (
            <div className="fixed bottom-4 left-1/2 z-40 -translate-x-1/2 flex flex-wrap items-center gap-3 rounded-2xl border border-emerald-500/40 bg-surface-card/95 px-4 py-2.5 shadow-xl backdrop-blur-md">
              <span className="text-xs font-semibold text-ink-primary tabular-nums">
                已选中 {selectedIds.length} 部条目
              </span>
              <button
                type="button"
                onClick={() => setSelectedIds([])}
                className="text-xs text-ink-muted hover:text-ink-primary"
              >
                清空
              </button>
              <button
                type="button"
                disabled={batchMigrating || !dstTaskId}
                onClick={() => void handleBatchMigrate()}
                className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-3.5 py-1.5 text-xs font-semibold text-white hover:bg-emerald-700 disabled:opacity-50"
              >
                {batchMigrating ? (
                  <Loader2 className="w-3.5 h-3.5 animate-spin" />
                ) : (
                  <ArrowRightLeft className="w-3.5 h-3.5" />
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
        onMigrated={() => void loadCatalog(srcTaskId, false)}
      />
    </div>
  );
});
