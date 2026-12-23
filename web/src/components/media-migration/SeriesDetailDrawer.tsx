import { useCallback, useEffect, useState } from 'react';
import {
  ArrowRightLeft,
  CheckCircle2,
  Clapperboard,
  ExternalLink,
  Layers,
  Loader2,
  RefreshCw,
} from 'lucide-react';
import { mediaCatalogApi } from '../../api/mediaCatalog';
import { notify } from '../../stores/toastStore';
import { Modal } from '../ui/Modal';
import { EpisodeProgressMatrix } from './EpisodeProgressMatrix';
import type {
  MediaCatalogCard,
  MediaCatalogEntryDetail,
  MediaMigrationGranularity,
} from '../../types/mediaCatalog';
import type { SyncTask } from '../../types/tasks';
import { cn } from './cn';

interface SeriesDetailDrawerProps {
  open: boolean;
  card: MediaCatalogCard | null;
  tasks: SyncTask[];
  defaultDstTaskId: string;
  onClose: () => void;
  onMigrated: () => void;
}

export function SeriesDetailDrawer({
  open,
  card,
  tasks,
  defaultDstTaskId,
  onClose,
  onMigrated,
}: SeriesDetailDrawerProps) {
  const [detail, setDetail] = useState<MediaCatalogEntryDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [savingGrouping, setSavingGrouping] = useState(false);
  const [activeSeason, setActiveSeason] = useState<number>(1);
  const [granularity, setGranularity] = useState<MediaMigrationGranularity>('series');
  const [dstTaskId, setDstTaskId] = useState(defaultDstTaskId);
  const [dstSubpath, setDstSubpath] = useState('');
  const [conflictPolicy, setConflictPolicy] = useState('skip_existing');
  const [refreshEmby, setRefreshEmby] = useState(true);
  const [refreshRclone, setRefreshRclone] = useState(true);
  const [migrating, setMigrating] = useState(false);

  useEffect(() => {
    setDstTaskId((prev) => prev || defaultDstTaskId);
  }, [defaultDstTaskId]);

  const cardTaskId = card?.task_id ?? '';
  const cardFolderId = card?.folder_id ?? '';

  const loadDetail = useCallback(
    async (forceRefresh = false) => {
      if (!cardTaskId || !cardFolderId) return;
      setLoading(true);
      try {
        const resp = await mediaCatalogApi.getEntryDetail(cardTaskId, cardFolderId, forceRefresh);
        setDetail(resp);
        const firstSeason =
          resp.seasons.find((s) => s.season_number > 0)?.season_number ??
          resp.seasons[0]?.season_number ??
          1;
        setActiveSeason(firstSeason);
      } catch (err) {
        notify('error', err instanceof Error ? err.message : '加载条目详情失败');
      } finally {
        setLoading(false);
      }
    },
    [cardTaskId, cardFolderId]
  );

  useEffect(() => {
    if (open && cardTaskId && cardFolderId) {
      setGranularity('series');
      setDetail(null);
      void loadDetail(false);
    }
  }, [open, cardTaskId, cardFolderId, loadDetail]);

  const currentSeason = detail?.seasons.find((s) => s.season_number === activeSeason) ?? null;
  const canMigrateSeason = Boolean(currentSeason && currentSeason.folder_id);
  const targetTasks = tasks.filter((t) => t.id !== card?.task_id);

  const handleGroupingChange = async (value: string) => {
    if (!detail || !card) return;
    setSavingGrouping(true);
    try {
      let grouping_mode = 'auto';
      let episode_group_id = '';
      let episode_group_name = '';
      if (value === 'tmdb_default') {
        grouping_mode = 'tmdb_default';
      } else if (value === 'bangumi') {
        grouping_mode = 'bangumi';
      } else if (value.startsWith('eg:')) {
        grouping_mode = 'tmdb_episode_group';
        episode_group_id = value.slice(3);
        episode_group_name =
          detail.available_episode_groups.find((g) => g.id === episode_group_id)?.name ?? '';
      }
      const updated = await mediaCatalogApi.saveOverride({
        task_id: card.task_id,
        folder_id: card.folder_id,
        tmdb_id: detail.card.tmdb_id,
        bangumi_id: detail.card.bangumi_id,
        grouping_mode,
        episode_group_id,
        episode_group_name,
      });
      setDetail(updated);
      notify('success', `已切换编集方式：${updated.card.grouping_label}`);
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '切换编集方式失败');
    } finally {
      setSavingGrouping(false);
    }
  };

  const handleMigrate = async () => {
    if (!card || !dstTaskId) {
      notify('error', '请先选择目标同步任务');
      return;
    }
    if (granularity === 'season' && !canMigrateSeason) {
      notify('error', '当前季缺少独立季子目录，请改用「迁移整部剧集」');
      return;
    }
    setMigrating(true);
    try {
      const resp = await mediaCatalogApi.migrate({
        src_task_id: card.task_id,
        dst_task_id: dstTaskId,
        dst_subpath: dstSubpath.trim(),
        conflict_policy: conflictPolicy,
        refresh_emby: refreshEmby,
        refresh_rclone: refreshRclone,
        items: [
          {
            folder_id: card.folder_id,
            granularity,
            season_number: granularity === 'season' ? currentSeason?.season_number : null,
            season_folder_id: granularity === 'season' ? currentSeason?.folder_id : '',
            season_folder_name: granularity === 'season' ? currentSeason?.folder_name : '',
          },
        ],
      });
      if (resp.errors.length > 0) {
        notify('error', `迁移完成但有 ${resp.errors.length} 项警告：${resp.errors[0]}`);
      } else {
        notify(
          'success',
          `迁移成功：搬移 ${resp.moved_meta_files} 个本地元数据，重建 ${resp.regenerated_strms} 个 STRM`
        );
      }
      onMigrated();
      onClose();
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '媒体迁移失败');
    } finally {
      setMigrating(false);
    }
  };

  const selectedGroupingValue = detail
    ? detail.card.grouping_mode === 'tmdb_episode_group' && detail.selected_episode_group_id
      ? `eg:${detail.selected_episode_group_id}`
      : detail.card.grouping_mode === 'tmdb_default'
        ? 'tmdb_default'
        : detail.card.grouping_mode === 'bangumi'
          ? 'bangumi'
          : 'auto'
    : 'auto';

  return (
    <Modal
      open={open}
      title={detail?.card.title ?? card?.title ?? '媒体详情与无损迁移'}
      subtitle={detail?.card.original_title || card?.cloud_path}
      headerIcon={<Clapperboard className="w-4 h-4 text-emerald-600 dark:text-emerald-400" />}
      widthCls="max-w-4xl"
      busy={migrating}
      onClose={onClose}
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <div className="text-xs text-ink-muted">
            {granularity === 'season'
              ? '单季迁移将自动复制根目录 tvshow.nfo 与海报，保留源端剩余季完整'
              : '整部迁移将无损搬移全部本地元数据、按目标任务重建 STRM 并通知 Emby'}
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              disabled={migrating}
              className="rounded-lg border border-border-default bg-surface-card px-3.5 py-1.5 text-xs font-medium text-ink-secondary hover:bg-surface-hover disabled:opacity-50"
            >
              取消
            </button>
            <button
              type="button"
              onClick={handleMigrate}
              disabled={migrating || !dstTaskId || (granularity === 'season' && !canMigrateSeason)}
              className="inline-flex items-center gap-1.5 rounded-lg bg-emerald-600 px-4 py-1.5 text-xs font-semibold text-white shadow-sm hover:bg-emerald-700 disabled:opacity-50"
            >
              {migrating ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <ArrowRightLeft className="w-3.5 h-3.5" />
              )}
              {granularity === 'season' && currentSeason
                ? `无损迁移 ${currentSeason.season_name}`
                : '开始无损迁移'}
            </button>
          </div>
        </div>
      }
    >
      {loading && !detail ? (
        <div className="flex flex-col items-center justify-center py-16 text-sm text-ink-muted gap-3">
          <Loader2 className="w-6 h-6 animate-spin text-emerald-500" />
          <span>正在解析多版本分集进度与官方编集信息...</span>
        </div>
      ) : detail ? (
        <div className="space-y-5">
          <div className="flex flex-col sm:flex-row gap-4 rounded-2xl border border-border-default bg-surface-subtle/40 p-3.5">
            <div className="w-24 sm:w-28 shrink-0 aspect-[2/3] overflow-hidden rounded-xl bg-surface-subtle border border-border-subtle">
              {detail.card.poster_url ? (
                <img
                  src={detail.card.poster_url}
                  alt={detail.card.title}
                  className="h-full w-full object-cover"
                />
              ) : (
                <div className="flex h-full w-full items-center justify-center bg-slate-900 text-emerald-300">
                  <Clapperboard className="w-6 h-6" />
                </div>
              )}
            </div>

            <div className="min-w-0 flex-1 space-y-2.5">
              <div className="flex flex-wrap items-center gap-2">
                <span
                  className={cn(
                    'inline-flex items-center gap-1 rounded-md px-2.5 py-0.5 text-xs font-semibold',
                    detail.card.series_ended
                      ? 'bg-status-success-bg text-ink-success'
                      : 'bg-status-warn-bg text-ink-warn'
                  )}
                >
                  {detail.card.series_ended ? '全剧已完结' : detail.card.status || '连载中'}
                </span>
                {detail.card.year && (
                  <span className="rounded-full bg-surface-card border border-border-subtle px-2 py-0.5 text-xs text-ink-secondary tabular-nums">
                    {detail.card.year}
                  </span>
                )}
                {detail.card.tmdb_id && (
                  <a
                    href={`https://www.themoviedb.org/tv/${detail.card.tmdb_id}`}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 rounded-full bg-surface-card border border-border-subtle px-2 py-0.5 text-xs text-ink-secondary hover:text-ink-primary"
                  >
                    TMDB #{detail.card.tmdb_id}
                    <ExternalLink className="w-3 h-3" />
                  </a>
                )}
                {detail.card.bangumi_id && (
                  <a
                    href={`https://bgm.tv/subject/${detail.card.bangumi_id}`}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 rounded-full bg-surface-card border border-border-subtle px-2 py-0.5 text-xs text-ink-secondary hover:text-ink-primary"
                  >
                    Bangumi #{detail.card.bangumi_id}
                    <ExternalLink className="w-3 h-3" />
                  </a>
                )}
                <button
                  type="button"
                  onClick={() => void loadDetail(true)}
                  disabled={loading}
                  className="ml-auto inline-flex items-center gap-1 rounded-lg border border-border-default bg-surface-card px-2.5 py-1 text-xs text-ink-secondary hover:bg-surface-hover"
                >
                  <RefreshCw className={cn('w-3 h-3', loading && 'animate-spin')} />
                  刷新官方数据
                </button>
              </div>

              {detail.overview && (
                <p className="line-clamp-3 text-xs leading-relaxed text-ink-secondary">
                  {detail.overview}
                </p>
              )}

              <div className="flex flex-wrap items-center gap-2 pt-1">
                <label className="text-xs font-medium text-ink-muted flex items-center gap-1.5">
                  <Layers className="w-3.5 h-3.5" />
                  集数编集基准:
                </label>
                <select
                  aria-label="集数编集基准"
                  value={selectedGroupingValue}
                  disabled={savingGrouping}
                  onChange={(e) => void handleGroupingChange(e.target.value)}
                  className="rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1 text-xs text-ink-primary"
                >
                  <option value="auto">自动识别（当前：{detail.card.grouping_label}）</option>
                  <option value="tmdb_default">TMDB 默认季</option>
                  {detail.available_episode_groups.map((g) => (
                    <option key={g.id} value={`eg:${g.id}`}>
                      TMDB 剧集组：{g.name}（{g.group_count} 组 / {g.episode_count} 集）
                    </option>
                  ))}
                  {detail.bangumi_enabled && <option value="bangumi">Bangumi 番剧</option>}
                </select>
                {savingGrouping && (
                  <Loader2 className="w-3.5 h-3.5 animate-spin text-emerald-500" />
                )}
              </div>
            </div>
          </div>

          {detail.seasons.length > 0 && (
            <div className="space-y-3">
              <div className="flex flex-wrap items-center gap-2">
                {detail.seasons.map((s) => (
                  <button
                    key={s.season_number}
                    type="button"
                    onClick={() => setActiveSeason(s.season_number)}
                    className={cn(
                      'inline-flex items-center gap-1.5 rounded-lg border px-3 py-1.5 text-xs font-medium transition-colors',
                      activeSeason === s.season_number
                        ? 'border-emerald-500 bg-emerald-500/10 text-emerald-700 dark:text-emerald-300'
                        : 'border-border-default bg-surface-card text-ink-secondary hover:bg-surface-hover'
                    )}
                  >
                    <span>{s.season_name}</span>
                    {s.season_ended && <CheckCircle2 className="w-3 h-3 text-emerald-500" />}
                  </button>
                ))}
              </div>
              {currentSeason && <EpisodeProgressMatrix season={currentSeason} />}
            </div>
          )}

          <div className="rounded-2xl border border-border-default bg-surface-subtle/40 p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-semibold text-ink-primary">无损迁移目标与粒度设置</span>
              <div className="inline-flex rounded-lg border border-border-default bg-surface-card p-0.5 text-xs">
                <button
                  type="button"
                  onClick={() => setGranularity('series')}
                  className={cn(
                    'rounded-md px-2.5 py-1 font-medium transition-colors',
                    granularity === 'series'
                      ? 'bg-emerald-600 text-white'
                      : 'text-ink-secondary hover:text-ink-primary'
                  )}
                >
                  迁移整部剧集
                </button>
                <button
                  type="button"
                  disabled={!canMigrateSeason}
                  onClick={() => setGranularity('season')}
                  className={cn(
                    'rounded-md px-2.5 py-1 font-medium transition-colors disabled:opacity-40',
                    granularity === 'season'
                      ? 'bg-emerald-600 text-white'
                      : 'text-ink-secondary hover:text-ink-primary'
                  )}
                >
                  仅迁移 {currentSeason?.season_name ?? '当前季'}
                </button>
              </div>
            </div>

            <div className="grid grid-cols-1 sm:grid-cols-3 gap-3">
              <label className="space-y-1 text-xs">
                <span className="text-ink-muted">目标同步任务</span>
                <select
                  aria-label="目标同步任务"
                  value={dstTaskId}
                  onChange={(e) => setDstTaskId(e.target.value)}
                  className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
                >
                  <option value="">请选择目标任务...</option>
                  {targetTasks.map((t) => (
                    <option key={t.id} value={t.id}>
                      {t.name}
                    </option>
                  ))}
                </select>
              </label>

              <label className="space-y-1 text-xs">
                <span className="text-ink-muted">目标子目录（可选）</span>
                <input
                  type="text"
                  value={dstSubpath}
                  onChange={(e) => setDstSubpath(e.target.value)}
                  placeholder="如：2026年1月新番"
                  className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
                />
              </label>

              <label className="space-y-1 text-xs">
                <span className="text-ink-muted">同名元数据冲突策略</span>
                <select
                  aria-label="同名元数据冲突策略"
                  value={conflictPolicy}
                  onChange={(e) => setConflictPolicy(e.target.value)}
                  className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
                >
                  <option value="skip_existing">保留目标已有（推荐）</option>
                  <option value="keep_newer">保留修改时间较新</option>
                  <option value="overwrite">覆盖目标元数据</option>
                </select>
              </label>
            </div>

            <div className="flex flex-wrap items-center gap-4 pt-1 text-xs text-ink-secondary">
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={refreshEmby}
                  onChange={(e) => setRefreshEmby(e.target.checked)}
                />
                迁移后自动刷新 Emby 源/目标媒体库
              </label>
              <label className="inline-flex items-center gap-1.5 cursor-pointer">
                <input
                  type="checkbox"
                  checked={refreshRclone}
                  onChange={(e) => setRefreshRclone(e.target.checked)}
                />
                同时触发 Rclone / Alist 目录缓存刷新
              </label>
            </div>
          </div>
        </div>
      ) : null}
    </Modal>
  );
}
