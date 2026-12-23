export const DOT_MOVIE_PRESET =
  '{{title}} ({{year}})/{{title}} ({{year}}) {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}';

export const DOT_TV_PRESET =
  '{{title}} ({{year}})/Season {{season}}/{{title}} {{season_episode}} {{videoFormat}}{% if resourceType %}.{{resourceType}}{% endif %}{% if language %}.{{language}}{% endif %}{% if releaseGroup %}.{{releaseGroup}}{% endif %}{{fileExt}}';

export const CLASSIC_MOVIE_PRESET =
  '{{title}}{% if year %} ({{year}}){% endif %}/{{title}}{% if year %} ({{year}}){% endif %}{% if part %}-{{part}}{% endif %}{% if videoFormat %} - {{videoFormat}}{% endif %}{% if releaseGroup %}-{{releaseGroup}}{% endif %}{{fileExt}}';

export const CLASSIC_TV_PRESET =
  '{{title}}{% if year %} ({{year}}){% endif %}/Season {{season}}/{{title}} - {{season_episode}}{% if videoFormat %} - {{videoFormat}}{% endif %}{% if releaseGroup %}-{{releaseGroup}}{% endif %}{{fileExt}}';

export const DEFAULT_SAMPLE_PATH = '药屋少女的呢喃 S01E59 1080p.简日双语.喵萌奶茶屋.strm';

export const MATCHED_BY_LABEL: Record<string, string> = {
  movie_template: '电影模板反解',
  tv_template: '剧集模板反解',
  regex_fallback: '通用正则兜底',
};

export type MoviePilotSampleKind = 'episode' | 'movie';

export const SAMPLE_KIND_OPTIONS = [
  { value: 'episode', label: '剧集' },
  { value: 'movie', label: '电影' },
] as const;

export function parseTimeoutDraft(raw: string): number | null {
  const trimmed = raw.trim();
  if (!trimmed || !/^\d+$/.test(trimmed)) return null;
  const n = Number.parseInt(trimmed, 10);
  return Number.isFinite(n) && n >= 1 && n <= 15 ? n : null;
}

export function resolveTimeoutOnBlur(raw: string, fallback: number): number {
  const trimmed = raw.trim();
  if (!trimmed || !/^\d+$/.test(trimmed)) return fallback;
  const n = Number.parseInt(trimmed, 10);
  return Number.isFinite(n) ? Math.min(15, Math.max(1, n)) : 3;
}
