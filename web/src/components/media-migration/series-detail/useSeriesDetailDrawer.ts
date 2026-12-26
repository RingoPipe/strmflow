import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { mediaCatalogApi } from '../../../api/mediaCatalog';
import { cacheMediaEntryDetail, getMediaCatalogState } from '../../../stores/mediaCatalogStore';
import { notify } from '../../../stores/toastStore';
import type {
  MediaCatalogCard,
  MediaCatalogEntryDetail,
  MediaMigrationGranularity,
  MergeableVersionCluster,
  SharedMetaSyncMode,
} from '../../../types/mediaCatalog';
import type { SyncTask } from '../../../types/tasks';
import { validateReleaseGroupName } from '../episode-matrix/episodeMatrixUtils';
import { validateSubpath } from '../migration-rules/ruleHelpers';
import {
  buildPosterSrc,
  getFooterHint,
  getPrimaryButtonLabel,
  parseGroupingOverride,
  resolveInitialSeason,
  resolveSelectedGroupingValue,
} from './seriesDetailUtils';

export interface UseSeriesDetailDrawerOptions {
  open: boolean;
  card: MediaCatalogCard | null;
  tasks: SyncTask[];
  defaultDstTaskId: string;
  posterBust?: number;
  onClose: () => void;
  onMigrated: () => void;
}

export function useSeriesDetailDrawer({
  open,
  card,
  tasks,
  defaultDstTaskId,
  posterBust,
  onClose,
  onMigrated,
}: UseSeriesDetailDrawerOptions) {
  const [detail, setDetail] = useState<MediaCatalogEntryDetail | null>(null);
  const [loading, setLoading] = useState(false);
  const [loadError, setLoadError] = useState<string | null>(null);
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

  const cardTaskId = card?.task_id ?? '';
  const cardFolderId = card?.folder_id ?? '';

  useEffect(() => {
    setDstTaskId((prev) => {
      if (prev && prev !== cardTaskId) return prev;
      return defaultDstTaskId && defaultDstTaskId !== cardTaskId ? defaultDstTaskId : '';
    });
  }, [defaultDstTaskId, cardTaskId]);

  const detailAbortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);
  const activeEntryKeyRef = useRef('');
  const groupingSeqRef = useRef(0);
  const migratingRef = useRef(false);
  const mergingRef = useRef(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      detailAbortRef.current?.abort();
    };
  }, []);

  const loadDetail = useCallback(
    async (forceRefresh = false) => {
      if (!cardTaskId || !cardFolderId) return;
      const cacheKey = `${cardTaskId}:${cardFolderId}`;
      if (!forceRefresh) {
        const cached = getMediaCatalogState().detailByKey[cacheKey];
        if (cached) {
          detailAbortRef.current?.abort();
          setLoading(false);
          setLoadError(null);
          setDetail(cached);
          setActiveSeason((prev) => resolveInitialSeason(cached.seasons, prev));
          return;
        }
      }
      detailAbortRef.current?.abort();
      const controller = new AbortController();
      detailAbortRef.current = controller;
      setLoading(true);
      setLoadError(null);
      try {
        const resp = await mediaCatalogApi.getEntryDetail(cardTaskId, cardFolderId, forceRefresh, {
          signal: controller.signal,
        });
        if (controller.signal.aborted || !mountedRef.current) return;
        cacheMediaEntryDetail(cardTaskId, cardFolderId, resp);
        setDetail(resp);
        if (forceRefresh) {
          setDetailPosterBust(Date.now());
        }
        setActiveSeason((prev) => resolveInitialSeason(resp.seasons, prev));
      } catch (err) {
        if (controller.signal.aborted || !mountedRef.current) return;
        const msg = err instanceof Error ? err.message : '加载条目详情失败';
        setLoadError(msg);
        notify('error', msg);
      } finally {
        if (!controller.signal.aborted && mountedRef.current) {
          setLoading(false);
        }
      }
    },
    [cardTaskId, cardFolderId]
  );

  useEffect(() => {
    const nextKey = open && cardTaskId && cardFolderId ? `${cardTaskId}:${cardFolderId}` : '';
    activeEntryKeyRef.current = nextKey;
    if (nextKey) {
      setGranularity('series');
      setSelectedVersionKey('');
      setIncludeClusterMembers(true);
      setSharedMetaMode('copy');
      setPostMergeChoice('none');
      setPostMergeCustomGroup('');
      setDetailPosterBust(0);
      setLoadError(null);
      const cached = getMediaCatalogState().detailByKey[nextKey] ?? null;
      setDetail(cached);
      void loadDetail(false);
    } else {
      detailAbortRef.current?.abort();
      setLoading(false);
      setLoadError(null);
    }
    return () => {
      detailAbortRef.current?.abort();
    };
  }, [open, cardTaskId, cardFolderId, loadDetail]);

  const safeSeasons = useMemo(
    () => (Array.isArray(detail?.seasons) ? detail.seasons : []),
    [detail?.seasons]
  );
  const safeMovieVersions = useMemo(
    () => (Array.isArray(detail?.movie_versions) ? detail.movie_versions : []),
    [detail?.movie_versions]
  );
  const safeTasks = useMemo(() => (Array.isArray(tasks) ? tasks : []), [tasks]);

  const isMovie = detail?.card?.media_kind === 'movie';
  const currentSeason = isMovie
    ? null
    : (safeSeasons.find((s) => s.season_number === activeSeason) ?? null);
  const availableVersions = useMemo(
    () =>
      isMovie
        ? safeMovieVersions
        : Array.isArray(currentSeason?.versions)
          ? currentSeason.versions
          : [],
    [isMovie, safeMovieVersions, currentSeason]
  );
  const canMigrateSeason = Boolean(!isMovie && currentSeason && currentSeason.folder_id);
  const canMigrateVersion = availableVersions.length > 0;
  const targetTasks = safeTasks.filter((t) => t.id !== card?.task_id);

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

  const activeCluster = useMemo(() => {
    const clusters = Array.isArray(currentSeason?.mergeable_clusters)
      ? currentSeason.mergeable_clusters
      : [];
    return (
      clusters.find(
        (c) =>
          Array.isArray(c.member_version_keys) && c.member_version_keys.includes(selectedVersionKey)
      ) ?? null
    );
  }, [currentSeason, selectedVersionKey]);

  const dstSubpathError = validateSubpath(dstSubpath);
  const useClusterForMigrate = Boolean(
    granularity === 'version' && activeCluster && includeClusterMembers
  );
  const customPostMergeError =
    useClusterForMigrate && postMergeChoice === '__custom__' && postMergeCustomGroup.length > 0
      ? validateReleaseGroupName(postMergeCustomGroup)
      : null;
  const isCustomPostMergeIncomplete =
    useClusterForMigrate &&
    postMergeChoice === '__custom__' &&
    validateReleaseGroupName(postMergeCustomGroup) !== null;

  const effectiveBust = Math.max(posterBust ?? 0, detailPosterBust);
  const detailPosterSrc = buildPosterSrc(detail?.card?.poster_url, effectiveBust);

  useEffect(() => {
    setPosterFailed(false);
  }, [detailPosterSrc]);

  const handleSelectVersionForMigrate = useCallback((versionKey: string) => {
    setGranularity('version');
    setSelectedVersionKey(versionKey);
  }, []);

  const handleGroupingChange = async (value: string) => {
    if (!detail || !card) return;
    const reqTaskId = card.task_id;
    const reqFolderId = card.folder_id;
    const reqKey = `${reqTaskId}:${reqFolderId}`;
    const seq = ++groupingSeqRef.current;
    setSavingGrouping(true);
    try {
      const { grouping_mode, episode_group_id, episode_group_name } = parseGroupingOverride(
        value,
        detail
      );
      const updated = await mediaCatalogApi.saveOverride({
        task_id: reqTaskId,
        folder_id: reqFolderId,
        tmdb_id: detail.card.tmdb_id,
        bangumi_id: detail.card.bangumi_id,
        grouping_mode,
        episode_group_id,
        episode_group_name,
      });
      cacheMediaEntryDetail(reqTaskId, reqFolderId, updated);
      if (
        !mountedRef.current ||
        activeEntryKeyRef.current !== reqKey ||
        seq !== groupingSeqRef.current
      ) {
        return;
      }
      setDetail(updated);
      notify('success', `已切换编集方式：${updated.card.grouping_label}`);
    } catch (err) {
      if (
        !mountedRef.current ||
        activeEntryKeyRef.current !== reqKey ||
        seq !== groupingSeqRef.current
      ) {
        return;
      }
      notify('error', err instanceof Error ? err.message : '切换编集方式失败');
    } finally {
      if (mountedRef.current && seq === groupingSeqRef.current) {
        setSavingGrouping(false);
      }
    }
  };

  const handleMergeClusterInPlace = async (
    cluster: MergeableVersionCluster,
    targetGroup: string
  ) => {
    if (!card || mergingRef.current) return;
    const reqKey = `${card.task_id}:${card.folder_id}`;
    mergingRef.current = true;
    try {
      const resp = await mediaCatalogApi.mergeVersions({
        task_id: card.task_id,
        file_ids: Array.isArray(cluster.member_file_ids) ? cluster.member_file_ids : [],
        source_release_groups: Array.isArray(cluster.member_release_groups)
          ? cluster.member_release_groups
          : [],
        target_release_group: targetGroup,
        refresh_emby: refreshEmby,
      });
      const respErrors = Array.isArray(resp?.errors) ? resp.errors : [];
      if (respErrors.length > 0) {
        notify('error', `合并完成但有 ${respErrors.length} 项警告：${respErrors[0]}`);
      } else {
        notify(
          'success',
          `已规范合并：重命名 ${resp.renamed_cloud_files} 个网盘文件、${resp.renamed_local_strms} 个 STRM、${resp.renamed_local_meta_files} 个配对元数据`
        );
      }
      if (!mountedRef.current || activeEntryKeyRef.current !== reqKey) return;
      await loadDetail(true);
      if (mountedRef.current && activeEntryKeyRef.current === reqKey) {
        onMigrated();
      }
    } catch (err) {
      if (!mountedRef.current) return;
      notify('error', err instanceof Error ? err.message : '版本命名合并失败');
    } finally {
      mergingRef.current = false;
    }
  };

  const handleMigrate = async () => {
    if (migratingRef.current) return;
    if (!card || !dstTaskId) {
      notify('error', '请先选择目标同步任务');
      return;
    }
    if (dstTaskId === card.task_id) {
      notify('error', '目标同步任务不能与源任务相同');
      return;
    }
    if (dstSubpathError) {
      notify('error', dstSubpathError);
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
    if (isCustomPostMergeIncomplete) {
      notify(
        'error',
        validateReleaseGroupName(postMergeCustomGroup) ?? '请输入有效的自定义制作组名称'
      );
      return;
    }
    const useCluster = useClusterForMigrate;
    const versionFileIds = useCluster
      ? Array.isArray(activeCluster?.member_file_ids)
        ? activeCluster.member_file_ids
        : []
      : Array.isArray(selectedVersion?.file_ids)
        ? selectedVersion.file_ids
        : Array.isArray(selectedVersion?.cells)
          ? selectedVersion.cells.map((c) => c.file_id ?? '').filter(Boolean)
          : [];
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

    const reqKey = `${card.task_id}:${card.folder_id}`;
    migratingRef.current = true;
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
      const respErrors = Array.isArray(resp?.errors) ? resp.errors : [];
      if (respErrors.length > 0) {
        notify('error', `迁移完成但有 ${respErrors.length} 项警告：${respErrors[0]}`);
      } else {
        notify(
          'success',
          `迁移成功：搬移 ${resp.moved_meta_files} 个本地元数据，重建 ${resp.regenerated_strms} 个 STRM`
        );
      }
      if (!mountedRef.current || activeEntryKeyRef.current !== reqKey) return;
      onMigrated();
      onClose();
    } catch (err) {
      if (!mountedRef.current) return;
      notify('error', err instanceof Error ? err.message : '媒体迁移失败');
    } finally {
      migratingRef.current = false;
      if (mountedRef.current) {
        setMigrating(false);
      }
    }
  };

  const selectedGroupingValue = resolveSelectedGroupingValue(detail);
  const footerHint = getFooterHint(granularity, sharedMetaMode, isMovie);
  const primaryButtonLabel = getPrimaryButtonLabel(granularity, selectedVersion, currentSeason);

  return {
    detail,
    loading,
    loadError,
    savingGrouping,
    activeSeason,
    setActiveSeason,
    granularity,
    setGranularity,
    selectedVersionKey,
    setSelectedVersionKey,
    includeClusterMembers,
    setIncludeClusterMembers,
    postMergeChoice,
    setPostMergeChoice,
    postMergeCustomGroup,
    setPostMergeCustomGroup,
    sharedMetaMode,
    setSharedMetaMode,
    dstTaskId,
    setDstTaskId,
    dstSubpath,
    setDstSubpath,
    dstSubpathError,
    customPostMergeError,
    isCustomPostMergeIncomplete,
    conflictPolicy,
    setConflictPolicy,
    refreshEmby,
    setRefreshEmby,
    refreshRclone,
    setRefreshRclone,
    migrating,
    posterFailed,
    setPosterFailed,
    isMovie,
    safeSeasons,
    currentSeason,
    availableVersions,
    canMigrateSeason,
    canMigrateVersion,
    targetTasks,
    selectedVersion,
    activeCluster,
    detailPosterSrc,
    selectedGroupingValue,
    footerHint,
    primaryButtonLabel,
    loadDetail,
    handleSelectVersionForMigrate,
    handleGroupingChange,
    handleMergeClusterInPlace,
    handleMigrate,
  };
}
