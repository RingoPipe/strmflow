import type {
  MediaCatalogEntryDetail,
  MediaMigrationGranularity,
  SeasonCatalogDetail,
  SharedMetaSyncMode,
  VersionProgressRow,
} from '../../../types/mediaCatalog';

export function resolveInitialSeason(seasons: SeasonCatalogDetail[], prevSeason: number): number {
  const safeSeasons = Array.isArray(seasons) ? seasons : [];
  if (safeSeasons.some((s) => s.season_number === prevSeason)) {
    return prevSeason;
  }
  return (
    safeSeasons.find((s) => s.season_number > 0)?.season_number ??
    safeSeasons[0]?.season_number ??
    1
  );
}

export function buildPosterSrc(posterUrl: string | undefined, effectiveBust: number): string {
  if (!posterUrl) return '';
  if (!effectiveBust) return posterUrl;
  return `${posterUrl}${posterUrl.includes('?') ? '&' : '?'}_v=${effectiveBust}`;
}

export function resolveSelectedGroupingValue(detail: MediaCatalogEntryDetail | null): string {
  if (!detail?.card) return 'auto';
  if (detail.card.grouping_mode === 'tmdb_episode_group' && detail.selected_episode_group_id) {
    return `eg:${detail.selected_episode_group_id}`;
  }
  if (detail.card.grouping_mode === 'tmdb_default') return 'tmdb_default';
  if (detail.card.grouping_mode === 'bangumi') return 'bangumi';
  return 'auto';
}

export function parseGroupingOverride(
  value: string,
  detail: MediaCatalogEntryDetail
): {
  grouping_mode: string;
  episode_group_id: string;
  episode_group_name: string;
} {
  let grouping_mode = 'auto';
  let episode_group_id = '';
  let episode_group_name = '';
  const groups = Array.isArray(detail?.available_episode_groups)
    ? detail.available_episode_groups
    : [];
  if (value === 'tmdb_default') {
    grouping_mode = 'tmdb_default';
  } else if (value === 'bangumi') {
    grouping_mode = 'bangumi';
  } else if (value.startsWith('eg:')) {
    grouping_mode = 'tmdb_episode_group';
    episode_group_id = value.slice(3);
    episode_group_name = groups.find((g) => g.id === episode_group_id)?.name ?? '';
  }
  return { grouping_mode, episode_group_id, episode_group_name };
}

export function getFooterHint(
  granularity: MediaMigrationGranularity,
  sharedMetaMode: SharedMetaSyncMode,
  isMovie: boolean
): string {
  if (granularity === 'version') {
    return sharedMetaMode === 'copy'
      ? '单版本迁移将移动该版本单集字幕/NFO，并复制共享剧集与季元数据到目标，源端剩余版本完整保留'
      : '单版本迁移将移动该版本单集字幕/NFO，不复制共享整体元数据（由目标端 Emby 自行刮削）';
  }
  if (granularity === 'season') {
    return sharedMetaMode === 'copy'
      ? '单季迁移将移动本季目录，并复制剧集根目录 tvshow.nfo 与海报到目标，源端剩余季保持完整'
      : '单季迁移将移动本季目录，不复制剧集根目录整体元数据（由目标端 Emby 自行刮削）';
  }
  return isMovie
    ? '整部电影迁移将无损搬移全部本地元数据、按目标任务重建 STRM 并通知 Emby'
    : '整部迁移将无损搬移全部本地元数据、按目标任务重建 STRM 并通知 Emby';
}

export function getPrimaryButtonLabel(
  granularity: MediaMigrationGranularity,
  selectedVersion: VersionProgressRow | null,
  currentSeason: SeasonCatalogDetail | null
): string {
  if (granularity === 'version' && selectedVersion) {
    return `无损迁移 ${selectedVersion.release_group}`;
  }
  if (granularity === 'season' && currentSeason) {
    return `无损迁移 ${currentSeason.season_name}`;
  }
  return '开始无损迁移';
}
