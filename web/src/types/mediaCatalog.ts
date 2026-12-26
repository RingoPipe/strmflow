type EpisodeCellState = 'present' | 'aired_missing' | 'unaired';

export interface VersionEpisodeCell {
  episode: number;
  state: EpisodeCellState;
  file_id?: string;
  file_name: string;
  file_size: number;
  air_date: string;
  ep_title: string;
}

export interface VersionProgressRow {
  version_key: string;
  release_group: string;
  quality: string;
  language: string;
  present_count: number;
  expected_count: number;
  aired_count: number;
  complete: boolean;
  latest_modified_at: number;
  file_ids?: string[];
  cells: VersionEpisodeCell[];
}

export interface MergeableVersionCluster {
  cluster_id: string;
  season_number: number;
  quality: string;
  member_version_keys: string[];
  member_release_groups: string[];
  member_file_ids: string[];
  is_complementary: boolean;
  combined_episode_count: number;
  suggested_release_group: string;
}

interface SeasonBriefSummary {
  season_number: number;
  season_name: string;
  folder_id: string;
  folder_name: string;
  present_episodes: number;
  expected_episodes: number;
  aired_episodes: number;
  season_ended: boolean;
  version_count: number;
}

export interface SeasonCatalogDetail {
  season_number: number;
  season_name: string;
  folder_id: string;
  folder_name: string;
  expected_episodes: number;
  aired_episodes: number;
  season_ended: boolean;
  latest_air_date: string;
  versions: VersionProgressRow[];
  mergeable_clusters?: MergeableVersionCluster[];
}

interface TmdbEpisodeGroupBrief {
  id: string;
  name: string;
  group_type: number;
  group_count: number;
  episode_count: number;
  description: string;
}

export interface MediaCatalogCard {
  series_key: string;
  task_id: string;
  drive_id: string;
  folder_id: string;
  folder_name: string;
  rel_path: string;
  cloud_path: string;
  title: string;
  original_title: string;
  year: number | null;
  media_kind: 'tv' | 'movie' | string;
  tmdb_id: number | null;
  bangumi_id: number | null;
  status: string;
  series_ended: boolean;
  any_season_ended: boolean;
  grouping_mode: string;
  grouping_label: string;
  poster_url: string;
  has_local_poster: boolean;
  season_count: number;
  version_count: number;
  present_episodes: number;
  expected_episodes: number;
  aired_episodes: number;
  ready_for_archive: boolean;
  latest_modified_at: number;
  total_video_files: number;
  seasons_brief: SeasonBriefSummary[];
}

export interface MediaCatalogEntryDetail {
  card: MediaCatalogCard;
  overview: string;
  available_episode_groups: TmdbEpisodeGroupBrief[];
  selected_episode_group_id: string;
  seasons: SeasonCatalogDetail[];
  movie_versions?: VersionProgressRow[];
  has_tmdb_key: boolean;
  bangumi_enabled: boolean;
}

export interface MediaCatalogListResp {
  task_id: string;
  task_name: string;
  drive_id: string;
  has_tmdb_key: boolean;
  tmdb_source: 'global' | 'telegram_fallback' | 'none' | string;
  bangumi_enabled: boolean;
  enriching?: boolean;
  pending_enrich_count?: number;
  items: MediaCatalogCard[];
}

export interface MediaSeriesOverrideReq {
  task_id: string;
  folder_id: string;
  tmdb_id?: number | null;
  bangumi_id?: number | null;
  grouping_mode: string;
  episode_group_id?: string;
  episode_group_name?: string;
}

export type MediaMigrationGranularity = 'series' | 'season' | 'version';
export type SharedMetaSyncMode = 'copy' | 'skip';
export type MediaMigrationCompletionScope = 'season_ended' | 'series_ended';
export type MediaMigrationVersionPolicy =
  'all_versions' | 'preferred_groups' | 'any_version_quiet_days';
export type MediaMigrationExecutionMode = 'approval' | 'auto';
export type MediaMigrationConnectorClusterPolicy =
  'fallback_approval' | 'auto_merge' | 'migrate_as_is' | 'strict';

interface MediaCatalogMigrateItemReq {
  folder_id: string;
  granularity: MediaMigrationGranularity;
  season_number?: number | null;
  season_folder_id?: string;
  season_folder_name?: string;
  version_key?: string;
  file_ids?: string[];
  merge_target_group?: string;
  merge_source_groups?: string[];
}

export interface MediaCatalogMigrateReq {
  src_task_id: string;
  dst_task_id: string;
  dst_subpath?: string;
  conflict_policy: string;
  shared_meta_mode?: SharedMetaSyncMode;
  refresh_emby: boolean;
  refresh_rclone: boolean;
  items: MediaCatalogMigrateItemReq[];
}

export interface MediaCatalogMigrateResp {
  migrated_items: number;
  moved_meta_files: number;
  regenerated_strms: number;
  skipped_conflicts: number;
  errors: string[];
}

export interface MergeVersionsReq {
  task_id: string;
  file_ids: string[];
  source_release_groups: string[];
  target_release_group: string;
  refresh_emby: boolean;
}

export interface MergeVersionsResp {
  renamed_cloud_files: number;
  renamed_local_strms: number;
  renamed_local_meta_files: number;
  skipped: number;
  errors: string[];
}

export interface MediaMigrationRule {
  id: string;
  name: string;
  enabled: boolean;
  src_task_id: string;
  dst_task_id: string;
  dst_subpath: string;
  granularity: MediaMigrationGranularity;
  completion_scope: MediaMigrationCompletionScope;
  version_policy: MediaMigrationVersionPolicy;
  preferred_groups: string[];
  quiet_days: number;
  conflict_policy: string;
  shared_meta_mode?: SharedMetaSyncMode;
  refresh_emby: boolean;
  refresh_rclone: boolean;
  execution_mode: MediaMigrationExecutionMode;
  connector_cluster_policy?: MediaMigrationConnectorClusterPolicy;
  cron_expr: string;
  last_run_at?: string | null;
  last_summary: string;
}

interface RuleMatchCandidate {
  item_key: string;
  folder_id: string;
  title: string;
  granularity: MediaMigrationGranularity;
  season_number?: number | null;
  season_folder_id: string;
  season_folder_name: string;
  version_key?: string;
  file_ids?: string[];
  merge_target_group?: string;
  merge_source_groups?: string[];
  has_connector_cluster?: boolean;
  requires_approval?: boolean;
  summary: string;
}

export interface RuleEvalReport {
  rule_id: string;
  rule_name: string;
  dry_run: boolean;
  matched_count: number;
  executed_count: number;
  approval_batch_id?: string | null;
  candidates: RuleMatchCandidate[];
  errors: string[];
}

export interface PendingMediaMigrationItem {
  item_key: string;
  rule_id: string;
  rule_name: string;
  src_task_id: string;
  dst_task_id: string;
  dst_subpath: string;
  folder_id: string;
  title: string;
  granularity: MediaMigrationGranularity;
  season_number?: number | null;
  season_folder_id: string;
  season_folder_name: string;
  version_key?: string;
  file_ids?: string[];
  merge_target_group?: string;
  merge_source_groups?: string[];
  has_connector_cluster?: boolean;
  summary: string;
  conflict_policy: string;
  shared_meta_mode?: SharedMetaSyncMode;
  refresh_emby: boolean;
  refresh_rclone: boolean;
}
