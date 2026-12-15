import type { AppConfig, DashboardMediaResp, SyncTask } from '../../types';
import { formatBytes as formatBytesBase } from '../../utils/format';

export function formatDashboardBytes(bytes: number): string {
  return formatBytesBase(bytes, { emptyLabel: '', style: 'dashboard' });
}

interface DashboardMediaMetrics {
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

function normalizePosterTitleKey(raw: string): string {
  return raw
    .trim()
    .replace(/\s*[([（【]\s*(?:19|20)\d{2}\s*[)\]）】]\s*$/, '')
    .toLowerCase()
    .replace(/[\s\-_.:：·/\\()（）[\]【】!?！？,，'"`]+/g, '');
}

export function filterVisibleWall(
  mediaData: DashboardMediaResp | null,
  selectedLib: string
): DashboardMediaResp['latest_items'] {
  const items = mediaData?.latest_items ?? [];
  if (selectedLib !== 'ALL') {
    return items.filter((it) => it.library_name === selectedLib);
  }
  const seen = new Set<string>();
  const out: DashboardMediaResp['latest_items'] = [];
  for (const it of items) {
    const titleKey = normalizePosterTitleKey(it.name) || `${it.server_id}:${it.item_id}`;
    const key = `${titleKey}|${it.item_type.toLowerCase()}|${it.year ?? ''}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(it);
  }
  return out;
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
