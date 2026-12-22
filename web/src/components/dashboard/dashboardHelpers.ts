import type { AppConfig } from '../../types/config';
import type { DashboardMediaResp, MediaActivityRecord } from '../../types/dashboard';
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

const VIDEO_OR_STRM_EXT_RE = /\.(mkv|mp4|strm|ts|m2ts|avi|mov|wmv|flv|webm|iso)$/i;

function escapeRegExp(s: string): string {
  return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
}

function middleTruncate(text: string, maxLen = 34): string {
  const chars = Array.from(text);
  if (chars.length <= maxLen) return text;
  const tailLen = Math.min(14, Math.floor((maxLen - 1) / 2));
  const headLen = maxLen - 1 - tailLen;
  return `${chars.slice(0, headLen).join('')}…${chars.slice(chars.length - tailLen).join('')}`;
}

export function formatActivitySecondaryLabel(rec: MediaActivityRecord): string {
  const summary = rec.release_summary?.trim();
  if (summary) return summary;

  const raw = (rec.file_name || rec.rel_path || '').trim();
  if (!raw) return '';
  if (rec.action === 'folder_deleted') {
    return middleTruncate(raw, 34);
  }

  let trimmed = raw.replace(VIDEO_OR_STRM_EXT_RE, '').trim();
  const title = rec.media_title?.trim();
  if (title && trimmed.toLowerCase().startsWith(title.toLowerCase())) {
    trimmed = trimmed.slice(title.length).replace(/^[\s._\-–—·]+/, '');
  }

  const epTokens = (rec.episode_label || '')
    .split(/[·\s]+/)
    .map((t) => t.trim())
    .filter(Boolean);
  for (const tok of epTokens) {
    const re = new RegExp(`^${escapeRegExp(tok)}(?:[\\s._\\-–—·]+|$)`, 'i');
    if (re.test(trimmed)) {
      trimmed = trimmed.replace(re, '');
    }
  }

  const cleaned = trimmed.replace(/^[\s._\-–—·]+|[\s._\-–—·]+$/g, '');
  const candidate = cleaned.length > 0 ? cleaned : raw;
  return middleTruncate(candidate, 34);
}
