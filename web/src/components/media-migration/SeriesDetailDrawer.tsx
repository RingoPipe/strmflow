import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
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
import { cacheMediaEntryDetail, getMediaCatalogState } from '../../stores/mediaCatalogStore';
import { notify } from '../../stores/toastStore';
import { Modal } from '../ui/Modal';
import { EpisodeProgressMatrix } from './EpisodeProgressMatrix';
import type {
  MediaCatalogCard,
  MediaCatalogEntryDetail,
  MediaMigrationGranularity,
  MergeableVersionCluster,
  SharedMetaSyncMode,
} from '../../types/mediaCatalog';
import type { SyncTask } from '../../types/tasks';
import { cn } from './cn';

interface SeriesDetailDrawerProps {
  open: boolean;
  card: MediaCatalogCard | null;
  tasks: SyncTask[];
  defaultDstTaskId: string;
  posterBust?: number;
  onClose: () => void;
  onMigrated: () => void;
}

export function SeriesDetailDrawer({
  open,
  card,
  tasks,
  defaultDstTaskId,
  posterBust,
  onClose,
  onMigrated,
}: SeriesDetailDrawerProps) {
  const [detail, setDetail] = useState<MediaCatalogEntryDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [savingGrouping, setSavingGrouping] = useState(false);
  const [activeSeason, setActiveSeason] = useState<number>(1);
  const [granularity, setGranularity] = useState<MediaMigrationGranularity>('series');
  const [selectedVersionKey, setSelectedVersionKey] = useState('');
  const [includeClusterMembers, setIncludeClusterMembers] = useState(true);
  const [postMergeChoice, setPostMergeChoice] = useState('none');
  const [postMergeCustomGroup, setPostMergeCustomGroup] = useState('');
  const [sharedMetaMode, setSharedMetaMode] = useState<SharedMetaSyncMode>('copy');
  const [dstTaskId, setDstTaskId] = useState(defaultDstTaskId);
  const [dstSubpath, setDstSubpath] = useState('');
  const [conflictPolicy, setConflictPolicy] = useState('skip_existing');
  const [refreshEmby, setRefreshEmby] = useState(true);
  const [refreshRclone, setRefreshRclone] = useState(true);
  const [migrating, setMigrating] = useState(false);
  const [detailPosterBust, setDetailPosterBust] = useState(0);
  const [posterFailed, setPosterFailed] = useState(false);

  useEffect(() => {
    setDstTaskId((prev) => prev || defaultDstTaskId);
  }, [defaultDstTaskId]);

  const cardTaskId = card?.task_id ?? '';
  const cardFolderId = card?.folder_id ?? '';
  const detailAbortRef = useRef<AbortController | null>(null);

  const loadDetail = useCallback(
    async (forceRefresh = false) => {
      if (!cardTaskId || !cardFolderId) return;
      const cacheKey = `${cardTaskId}:${cardFolderId}`;
      if (!forceRefresh) {
        const cached = getMediaCatalogState().detailByKey[cacheKey];
        if (cached) {
          setDetail(cached);
          const firstSeason =
            cached.seasons.find((s) => s.season_number > 0)?.season_number ??
            cached.seasons[0]?.season_number ??
            1;
          setActiveSeason((prev) =>
            cached.seasons.some((s) => s.season_number === prev) ? prev : firstSeason
          );
          return;
        }
      }
      detailAbortRef.current?.abort();
      const controller = new AbortController();
      detailAbortRef.current = controller;
      setLoading(true);
      try {
        const resp = await mediaCatalogApi.getEntryDetail(cardTaskId, cardFolderId, forceRefresh, {
          signal: controller.signal,
        });
        if (controller.signal.aborted) return;
        cacheMediaEntryDetail(cardTaskId, cardFolderId, resp);
        setDetail(resp);
        if (forceRefresh) {
          setDetailPosterBust(Date.now());
        }
        const firstSeason =
          resp.seasons.find((s) => s.season_number > 0)?.season_number ??
          resp.seasons[0]?.season_number ??
          1;
        setActiveSeason((prev) =>
          resp.seasons.some((s) => s.season_number === prev) ? prev : firstSeason
        );
      } catch (err) {
        if (controller.signal.aborted) return;
        notify('error', err instanceof Error ? err.message : '加载条目详情失败');
      } finally {
        if (!controller.signal.aborted) {
          setLoading(false);
        }
      }
    },
    [cardTaskId, cardFolderId]
  );

  useEffect(() => {
    if (open && cardTaskId && cardFolderId) {
      setGranularity('series');
      setSelectedVersionKey('');
      setSharedMetaMode('copy');
      setPostMergeChoice('none');
      setPostMergeCustomGroup('');
      const cached = getMediaCatalogState().detailByKey[`${cardTaskId}:${cardFolderId}`] ?? null;
      setDetail(cached);
      void loadDetail(false);
    }
    return () => {
      detailAbortRef.current?.abort();
    };
  }, [open, cardTaskId, cardFolderId, loadDetail]);

  const isMovie = detail?.card.media_kind === 'movie';
  const currentSeason = isMovie
    ? null
    : (detail?.seasons.find((s) => s.season_number === activeSeason) ?? null);
  const availableVersions = useMemo(
    () => (isMovie ? (detail?.movie_versions ?? []) : (currentSeason?.versions ?? [])),
    [isMovie, detail?.movie_versions, currentSeason]
  );
  const canMigrateSeason = Boolean(!isMovie && currentSeason && currentSeason.folder_id);
  const canMigrateVersion = availableVersions.length > 0;
  const targetTasks = tasks.filter((t) => t.id !== card?.task_id);

  useEffect(() => {
    if (availableVersions.length === 0) {
      setSelectedVersionKey('');
      return;
    }
    if (!availableVersions.some((v) => v.version_key === selectedVersionKey)) {
      setSelectedVersionKey(availableVersions[0].version_key);
    }
  }, [availableVersions, selectedVersionKey]);

  const selectedVersion = useMemo(
    () => availableVersions.find((v) => v.version_key === selectedVersionKey) ?? null,
    [availableVersions, selectedVersionKey]
  );

  const activeCluster = useMemo(
    () =>
      (currentSeason?.mergeable_clusters ?? []).find((c) =>
        c.member_version_keys.includes(selectedVersionKey)
      ) ?? null,
    [currentSeason, selectedVersionKey]
  );

  const effectiveBust = Math.max(posterBust ?? 0, detailPosterBust);
  const detailPosterSrc = detail?.card.poster_url
    ? effectiveBust
      ? `${detail.card.poster_url}${detail.card.poster_url.includes('?') ? '&' : '?'}_v=${effectiveBust}`
      : detail.card.poster_url
    : '';

  useEffect(() => {
    setPosterFailed(false);
  }, [detailPosterSrc]);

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
      cacheMediaEntryDetail(card.task_id, card.folder_id, updated);
      setDetail(updated);
      notify('success', `已切换编集方式：${updated.card.grouping_label}`);
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '切换编集方式失败');
    } finally {
      setSavingGrouping(false);
    }
  };

  const handleMergeClusterInPlace = async (
    cluster: MergeableVersionCluster,
    targetGroup: string
  ) => {
    if (!card) return;
    try {
      const resp = await mediaCatalogApi.mergeVersions({
        task_id: card.task_id,
        file_ids: cluster.member_file_ids,
        source_release_groups: cluster.member_release_groups,
        target_release_group: targetGroup,
        refresh_emby: refreshEmby,
      });
      if (resp.errors.length > 0) {
        notify('error', `合并完成但有 ${resp.errors.length} 项警告：${resp.errors[0]}`);
      } else {
        notify(
          'success',
          `已规范合并：重命名 ${resp.renamed_cloud_files} 个网盘文件、${resp.renamed_local_strms} 个 STRM、${resp.renamed_local_meta_files} 个配对元数据`
        );
      }
      await loadDetail(true);
      onMigrated();
    } catch (err) {
      notify('error', err instanceof Error ? err.message : '版本命名合并失败');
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
    if (granularity === 'version' && !selectedVersion) {
      notify('error', '请先选择要迁移的单一版本');
      return;
    }
    const useCluster = Boolean(granularity === 'version' && activeCluster && includeClusterMembers);
    const versionFileIds = useCluster
      ? (activeCluster?.member_file_ids ?? [])
      : (selectedVersion?.file_ids ??
        selectedVersion?.cells.map((c) => c.file_id ?? '').filter(Boolean) ??
        []);
    if (granularity === 'version' && versionFileIds.length === 0) {
      notify('error', '当前所选版本未找到可迁移的视频文件');
      return;
    }
    const resolvedPostMergeTarget =
      useCluster && postMergeChoice !== 'none'
        ? postMergeChoice === '__custom__'
          ? postMergeCustomGroup.trim()
          : postMergeChoice
        : '';

    setMigrating(true);
    try {
      const resp = await mediaCatalogApi.migrate({
        src_task_id: card.task_id,
        dst_task_id: dstTaskId,
        dst_subpath: dstSubpath.trim(),
        conflict_policy: conflictPolicy,
        shared_meta_mode: sharedMetaMode,
        refresh_emby: refreshEmby,
        refresh_rclone: refreshRclone,
        items: [
          {
            folder_id: card.folder_id,
            granularity,
            season_number:
              granularity === 'season' || granularity === 'version'
                ? currentSeason?.season_number
                : null,
            season_folder_id:
              granularity === 'season' || granularity === 'version' ? currentSeason?.folder_id : '',
            season_folder_name:
              granularity === 'season' || granularity === 'version'
                ? currentSeason?.folder_name
                : '',
            version_key: granularity === 'version' ? selectedVersion?.version_key : '',
            file_ids: granularity === 'version' ? versionFileIds : [],
            merge_target_group: resolvedPostMergeTarget,
            merge_source_groups:
              resolvedPostMergeTarget && activeCluster ? activeCluster.member_release_groups : [],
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

  const footerHint =
    granularity === 'version'
      ? sharedMetaMode === 'copy'
        ? '单版本迁移将移动该版本单集字幕/NFO，并复制共享剧集与季元数据到目标，源端剩余版本完整保留'
        : '单版本迁移将移动该版本单集字幕/NFO，不复制共享整体元数据（由目标端 Emby 自行刮削）'
      : granularity === 'season'
        ? sharedMetaMode === 'copy'
          ? '单季迁移将移动本季目录，并复制剧集根目录 tvshow.nfo 与海报到目标，源端剩余季保持完整'
          : '单季迁移将移动本季目录，不复制剧集根目录整体元数据（由目标端 Emby 自行刮削）'
        : isMovie
          ? '整部电影迁移将无损搬移全部本地元数据、按目标任务重建 STRM 并通知 Emby'
          : '整部迁移将无损搬移全部本地元数据、按目标任务重建 STRM 并通知 Emby';

  const primaryButtonLabel =
    granularity === 'version' && selectedVersion
      ? `无损迁移 ${selectedVersion.release_group}`
      : granularity === 'season' && currentSeason
        ? `无损迁移 ${currentSeason.season_name}`
        : '开始无损迁移';

  return (
    <Modal
      open={open}
      title={detail?.card.title ?? card?.title ?? '媒体详情与无损迁移'}
      subtitle={detail?.card.original_title || card?.cloud_path}
      headerIcon={<Clapperboard className="w-4 h-4 text-ink-success" />}
      widthCls="max-w-4xl"
      busy={migrating}
      onClose={onClose}
      footer={
        <div className="flex w-full flex-wrap items-center justify-between gap-2">
          <div className="text-xs text-ink-muted">{footerHint}</div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              onClick={onClose}
              disabled={migrating}
              className="rounded-lg border border-border-default bg-surface-card px-3.5 py-1.5 text-xs font-medium text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary disabled:opacity-50"
            >
              取消
            </button>
            <button
              type="button"
              onClick={handleMigrate}
              disabled={
                migrating ||
                !dstTaskId ||
                (granularity === 'season' && !canMigrateSeason) ||
                (granularity === 'version' && !selectedVersion)
              }
              className="sf-btn-primary inline-flex items-center gap-1.5 rounded-lg border px-4 py-1.5 text-xs font-semibold shadow-sm disabled:opacity-50"
            >
              {migrating ? (
                <Loader2 className="w-3.5 h-3.5 animate-spin" />
              ) : (
                <ArrowRightLeft className="w-3.5 h-3.5" />
              )}
              {primaryButtonLabel}
            </button>
          </div>
        </div>
      }
    >
      {loading && !detail ? (
        <div className="flex flex-col items-center justify-center py-16 text-sm text-ink-muted gap-3">
          <Loader2 className="w-6 h-6 animate-spin text-ink-success" />
          <span>正在解析多版本分集进度与官方编集信息...</span>
        </div>
      ) : detail ? (
        <div className="space-y-5">
          <div className="flex flex-col sm:flex-row gap-4 rounded-xl border border-border-default bg-surface-subtle/50 p-3.5">
            <div className="w-24 sm:w-28 shrink-0 aspect-[2/3] overflow-hidden rounded-lg bg-surface-subtle border border-border-subtle">
              {detailPosterSrc && !posterFailed ? (
                <img
                  src={detailPosterSrc}
                  alt={detail.card.title}
                  decoding="async"
                  onError={() => setPosterFailed(true)}
                  className="h-full w-full object-cover"
                />
              ) : (
                <div className="flex h-full w-full items-center justify-center bg-surface-subtle text-ink-muted">
                  <Clapperboard className="w-6 h-6" />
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
                      : detail.card.series_ended
                        ? 'border-border-success bg-surface-success text-ink-success'
                        : 'border-border-warning bg-surface-warning text-ink-warning'
                  )}
                >
                  {isMovie
                    ? '电影'
                    : detail.card.series_ended
                      ? '全剧已完结'
                      : detail.card.status || '连载中'}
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
                    rel="noreferrer"
                    className="inline-flex items-center gap-1 rounded-md bg-surface-card border border-border-default px-2 py-0.5 text-xs text-ink-secondary hover:text-ink-primary"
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
                    className="inline-flex items-center gap-1 rounded-md bg-surface-card border border-border-default px-2 py-0.5 text-xs text-ink-secondary hover:text-ink-primary"
                  >
                    Bangumi #{detail.card.bangumi_id}
                    <ExternalLink className="w-3 h-3" />
                  </a>
                )}
                <button
                  type="button"
                  onClick={() => void loadDetail(true)}
                  disabled={loading}
                  className="ml-auto inline-flex items-center gap-1 rounded-lg border border-border-default bg-surface-card px-2.5 py-1 text-xs text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary"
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

              {!isMovie && (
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
                    <Loader2 className="w-3.5 h-3.5 animate-spin text-ink-success" />
                  )}
                </div>
              )}
            </div>
          </div>

          {isMovie && availableVersions.length > 0 && (
            <div className="rounded-xl border border-border-default surface-card overflow-hidden">
              <div className="flex items-center justify-between gap-2 border-b border-border-subtle bg-surface-subtle/60 px-3.5 py-2 text-xs font-medium text-ink-secondary">
                <span className="inline-flex items-center gap-1.5">
                  <Layers className="w-3.5 h-3.5 text-ink-muted" />
                  电影版本文件（{availableVersions.length} 个版本）
                </span>
              </div>
              <ul className="divide-y divide-border-subtle text-xs">
                {availableVersions.map((v) => {
                  const isSelected =
                    granularity === 'version' && selectedVersionKey === v.version_key;
                  return (
                    <li
                      key={v.version_key}
                      className={cn(
                        'flex flex-wrap items-center justify-between gap-2 px-3.5 py-2 transition-colors',
                        isSelected ? 'bg-surface-success/75' : 'hover:bg-surface-subtle/60'
                      )}
                    >
                      <div className="min-w-0 space-y-0.5">
                        <div className="flex items-center gap-1.5 font-semibold text-ink-primary">
                          <span className="truncate">{v.release_group}</span>
                          {v.quality && (
                            <span className="rounded border border-border-badge bg-surface-badge px-1.5 py-0.2 text-[10px] font-medium text-ink-badge">
                              {v.quality}
                            </span>
                          )}
                          {v.language && (
                            <span className="rounded border border-border-badge bg-surface-badge px-1.5 py-0.2 text-[10px] font-medium text-ink-badge">
                              {v.language}
                            </span>
                          )}
                        </div>
                        {v.cells[0]?.file_name && (
                          <div className="truncate text-[11px] text-ink-muted">
                            {v.cells[0].file_name}
                          </div>
                        )}
                      </div>
                      <button
                        type="button"
                        onClick={() => {
                          setGranularity('version');
                          setSelectedVersionKey(v.version_key);
                        }}
                        className={cn(
                          'inline-flex items-center gap-1 rounded-md border px-2.5 py-1 text-[11px] font-medium whitespace-nowrap shrink-0 transition-colors',
                          isSelected
                            ? 'sf-btn-primary border-transparent'
                            : 'border-border-default bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
                        )}
                      >
                        <ArrowRightLeft className="w-2.5 h-2.5 shrink-0" />
                        仅迁此版
                      </button>
                    </li>
                  );
                })}
              </ul>
            </div>
          )}

          {!isMovie && detail.seasons.length > 0 && (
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
                        ? 'border-border-success bg-surface-success text-ink-success'
                        : 'border-border-default bg-surface-card text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary'
                    )}
                  >
                    <span>{s.season_name}</span>
                    {s.season_ended && <CheckCircle2 className="w-3 h-3 text-ink-success" />}
                  </button>
                ))}
              </div>
              {currentSeason && (
                <EpisodeProgressMatrix
                  season={currentSeason}
                  selectedVersionKey={granularity === 'version' ? selectedVersionKey : ''}
                  onSelectVersionForMigrate={(vkey) => {
                    setGranularity('version');
                    setSelectedVersionKey(vkey);
                  }}
                  onMergeCluster={handleMergeClusterInPlace}
                />
              )}
            </div>
          )}

          <div className="rounded-xl border border-border-default bg-surface-subtle/50 p-4 space-y-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-semibold text-ink-primary">无损迁移目标与粒度设置</span>
              <div className="inline-flex rounded-lg border border-border-default bg-surface-card p-0.5 text-xs">
                <button
                  type="button"
                  onClick={() => setGranularity('series')}
                  className={cn(
                    'rounded-md px-2.5 py-1 font-medium transition-colors',
                    granularity === 'series'
                      ? 'bg-surface-accent text-ink-accent'
                      : 'text-ink-secondary hover:text-ink-primary'
                  )}
                >
                  {isMovie ? '迁移整部电影' : '迁移整部剧集'}
                </button>
                {!isMovie && (
                  <button
                    type="button"
                    disabled={!canMigrateSeason}
                    onClick={() => setGranularity('season')}
                    className={cn(
                      'rounded-md px-2.5 py-1 font-medium transition-colors disabled:opacity-40',
                      granularity === 'season'
                        ? 'bg-surface-accent text-ink-accent'
                        : 'text-ink-secondary hover:text-ink-primary'
                    )}
                  >
                    仅迁移 {currentSeason?.season_name ?? '当前季'}
                  </button>
                )}
                <button
                  type="button"
                  disabled={!canMigrateVersion}
                  onClick={() => setGranularity('version')}
                  className={cn(
                    'rounded-md px-2.5 py-1 font-medium transition-colors disabled:opacity-40',
                    granularity === 'version'
                      ? 'bg-surface-accent text-ink-accent'
                      : 'text-ink-secondary hover:text-ink-primary'
                  )}
                >
                  仅迁移单一版本
                </button>
              </div>
            </div>

            {granularity === 'version' && availableVersions.length > 0 && (
              <div className="space-y-2.5 rounded-xl border border-border-subtle bg-surface-card/80 p-3">
                <label className="block space-y-1 text-xs">
                  <span className="text-ink-muted">选择要迁移的版本</span>
                  <select
                    aria-label="选择迁移版本"
                    value={selectedVersionKey}
                    onChange={(e) => setSelectedVersionKey(e.target.value)}
                    className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
                  >
                    {availableVersions.map((v) => (
                      <option key={v.version_key} value={v.version_key}>
                        {isMovie
                          ? `${v.version_key}（${v.cells[0]?.file_name ?? `${v.present_count} 文件`}）`
                          : `${v.version_key}（${v.present_count}/${v.expected_count} 集）`}
                      </option>
                    ))}
                  </select>
                </label>

                {activeCluster && (
                  <div className="space-y-2 rounded-lg border border-border-warning bg-surface-warning/75 p-2.5 text-xs">
                    <label className="inline-flex items-center gap-1.5 cursor-pointer font-medium text-ink-primary">
                      <input
                        type="checkbox"
                        checked={includeClusterMembers}
                        onChange={(e) => setIncludeClusterMembers(e.target.checked)}
                      />
                      一并迁移同源互补版本（{activeCluster.member_release_groups.join(' / ')}，合计{' '}
                      {activeCluster.combined_episode_count} 集）
                    </label>
                    {includeClusterMembers && (
                      <div className="flex flex-wrap items-center gap-2 pt-0.5">
                        <span className="text-ink-muted">迁移后命名合并：</span>
                        <select
                          aria-label="迁移后命名合并方式"
                          value={postMergeChoice}
                          onChange={(e) => setPostMergeChoice(e.target.value)}
                          className="rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2 py-1 text-xs text-ink-primary"
                        >
                          <option value="none">不修改文件名（保持原样）</option>
                          {activeCluster.member_release_groups.map((g) => (
                            <option key={g} value={g}>
                              合并命名为：{g}
                            </option>
                          ))}
                          <option value="__custom__">自定义新制作组名...</option>
                        </select>
                        {postMergeChoice === '__custom__' && (
                          <input
                            type="text"
                            aria-label="迁移后自定义制作组名"
                            value={postMergeCustomGroup}
                            onChange={(e) => setPostMergeCustomGroup(e.target.value)}
                            placeholder="输入目标制作组名"
                            className="w-44 rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2 py-1 text-xs text-ink-primary"
                          />
                        )}
                      </div>
                    )}
                  </div>
                )}
              </div>
            )}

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

            {granularity !== 'series' && (
              <div className="grid grid-cols-1 sm:grid-cols-2 gap-3 items-end rounded-xl border border-border-subtle bg-surface-card/60 p-3">
                <label className="space-y-1 text-xs">
                  <span className="text-ink-muted">
                    共享整体元数据（tvshow.nfo / season.nfo / 海报）
                  </span>
                  <select
                    aria-label="共享整体元数据策略"
                    value={sharedMetaMode}
                    onChange={(e) => setSharedMetaMode(e.target.value as SharedMetaSyncMode)}
                    className="w-full rounded-lg border border-control-border hover:border-control-border-hover bg-surface-card px-2.5 py-1.5 text-xs text-ink-primary"
                  >
                    <option value="copy">复制到目标，源与目标均保留（推荐）</option>
                    <option value="skip">不同步整体元数据（由目标 Emby 自行刮削）</option>
                  </select>
                </label>
                <p className="text-[11px] leading-relaxed text-ink-muted">
                  单集配对字幕 / NFO /
                  缩略图始终随视频一同移动；若目标端已存在整体元数据，将按上方「同名元数据冲突策略」决定覆盖或跳过。
                </p>
              </div>
            )}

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
