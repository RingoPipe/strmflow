import type { AppConfig } from '../../types/config';
import type { DashboardMediaResp, MediaActivityRecord } from '../../types/dashboard';
import { formatBytes as formatBytesBase } from '../../utils/format';

export function toSafeNonNegativeInt(value: unknown): number {
  if (typeof value !== 'number' || !Number.isFinite(value) || value <= 0) {
    return 0;
  }
  return Math.trunc(value);
}

export function sanitizeExternalHttpUrl(raw?: string | null): string | undefined {
  if (typeof raw !== 'string') return undefined;
  const trimmed = raw.trim();
  if (!trimmed) return undefined;
  try {
    const parsed = new URL(trimmed);
    if (parsed.protocol === 'http:' || parsed.protocol === 'https:') {
      return trimmed;
    }
  } catch {
    return undefined;
  }
  return undefined;
}

export function sanitizePosterUrl(raw?: string | null): string | undefined {
  if (typeof raw !== 'string') return undefined;
  const trimmed = raw.trim();
  if (!trimmed) return undefined;
  if (trimmed.startsWith('/') && !trimmed.startsWith('//')) {
    return trimmed;
  }
  return sanitizeExternalHttpUrl(trimmed);
}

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
  const summaries = Array.isArray(mediaData?.emby_summaries) ? mediaData.emby_summaries : [];
  const totalSeries = summaries.reduce((acc, s) => acc + toSafeNonNegativeInt(s?.series_count), 0);
  const totalEpisodes = summaries.reduce(
    (acc, s) => acc + toSafeNonNegativeInt(s?.episode_count),
    0
  );
  const totalMovies = summaries.reduce((acc, s) => acc + toSafeNonNegativeInt(s?.movie_count), 0);
  const libraryNames = new Map<string, string>();
  for (const summary of summaries) {
    const libraries = Array.isArray(summary?.libraries) ? summary.libraries : [];
    for (const lib of libraries) {
      const name = typeof lib?.name === 'string' ? lib.name.trim() : '';
      if (name && !libraryNames.has(name)) {
        libraryNames.set(name, name);
      }
    }
  }

  return {
    totalSeries,
    totalEpisodes,
    totalMovies,
    allLibraries: Array.from(libraryNames.values()),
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
  const rawItems = Array.isArray(mediaData?.latest_items) ? mediaData.latest_items : [];
  const items = rawItems.filter((it): it is DashboardMediaResp['latest_items'][number] =>
    Boolean(it && typeof it === 'object')
  );
  if (selectedLib !== 'ALL') {
    return items.filter(
      (it) => (typeof it.library_name === 'string' ? it.library_name.trim() : '') === selectedLib
    );
  }
  const seen = new Set<string>();
  const out: DashboardMediaResp['latest_items'] = [];
  for (const it of items) {
    const rawName = typeof it.name === 'string' ? it.name : '';
    const titleKey =
      normalizePosterTitleKey(rawName) || `${it.server_id ?? ''}:${it.item_id ?? ''}`;
    const itemType = typeof it.item_type === 'string' ? it.item_type.toLowerCase() : '';
    const yearKey =
      typeof it.year === 'number' && Number.isFinite(it.year) && it.year > 0
        ? String(Math.trunc(it.year))
        : '';
    const key = `${titleKey}|${itemType}|${yearKey}`;
    if (seen.has(key)) continue;
    seen.add(key);
    out.push(it);
  }
  return out;
}

export function countActiveIntegrations(config: AppConfig | null | undefined): number {
  if (!config) return 0;
  const countEnabled = (list: Array<{ enabled?: boolean }> | null | undefined) =>
    Array.isArray(list) ? list.filter((item) => Boolean(item?.enabled)).length : 0;

  return (
    countEnabled(config.emby_servers) +
    countEnabled(config.rclone_targets) +
    countEnabled(config.alist_targets) +
    countEnabled(config.outbound_webhooks)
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
  const summary = typeof rec?.release_summary === 'string' ? rec.release_summary.trim() : '';
  if (summary) return summary;

  const fileName = typeof rec?.file_name === 'string' ? rec.file_name : '';
  const relPath = typeof rec?.rel_path === 'string' ? rec.rel_path : '';
  const raw = (fileName || relPath).trim();
  if (!raw) return '';
  if (rec.action === 'folder_deleted') {
    return middleTruncate(raw, 34);
  }

  let trimmed = raw.replace(VIDEO_OR_STRM_EXT_RE, '').trim();
  const title = typeof rec?.media_title === 'string' ? rec.media_title.trim() : '';
  if (title && trimmed.toLowerCase().startsWith(title.toLowerCase())) {
    trimmed = trimmed.slice(title.length).replace(/^[\s._\-–—·]+/, '');
  }

  const episodeLabel = typeof rec?.episode_label === 'string' ? rec.episode_label : '';
  const epTokens = episodeLabel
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
