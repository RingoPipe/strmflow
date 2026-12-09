import type { AppConfig, DashboardMediaResp, SyncTask } from '../../types';
import { formatBytes as formatBytesBase } from '../../utils/format';

export function formatDashboardBytes(bytes: number): string {
  return formatBytesBase(bytes, { emptyLabel: '', style: 'dashboard' });
}

export interface DashboardMediaMetrics {
  totalSeries: number;
  totalEpisodes: number;
  totalMovies: number;
  allLibraries: string[];
}

export function computeMediaMetrics(mediaData: DashboardMediaResp | null): DashboardMediaMetrics {
  const summaries = mediaData?.emby_summaries ?? [];
  const totalSeries = summaries.reduce((acc, s) => acc + s.series_count, 0);
  const totalEpisodes = summaries.reduce((acc, s) => acc + s.episode_count, 0);
  const totalMovies = summaries.reduce((acc, s) => acc + s.movie_count, 0);
  const allLibraries = Array.from(
    new Map(
      summaries
        .flatMap((s) => s.libraries)
        .filter((l) => l.name)
        .map((l) => [l.name, l.name])
    ).values()
  );

  return {
    totalSeries,
    totalEpisodes,
    totalMovies,
    allLibraries,
  };
}

export function filterVisibleWall(
  mediaData: DashboardMediaResp | null,
  selectedLib: string
): DashboardMediaResp['latest_items'] {
  return (mediaData?.latest_items ?? []).filter(
    (it) => selectedLib === 'ALL' || it.library_name === selectedLib
  );
}

export function countActiveIntegrations(config: AppConfig): number {
  return (
    config.emby_servers.filter((s) => s.enabled).length +
    config.rclone_targets.filter((r) => r.enabled).length +
    config.alist_targets.filter((a) => a.enabled).length +
    config.outbound_webhooks.filter((w) => w.enabled).length
  );
}

export function resolveTaskPaths(task: SyncTask): { srcPath: string; dstPath: string } {
  const firstMap = task.folder_mappings?.[0];
  const srcPath = firstMap?.cloud_path || task.cloud_monitor_path;
  const dstPath = firstMap?.strm_sub_dir
    ? `${task.strm_output_dir.replace(/\/$/, '')}/${firstMap.strm_sub_dir}`
    : task.strm_output_dir;

  return { srcPath, dstPath };
}
