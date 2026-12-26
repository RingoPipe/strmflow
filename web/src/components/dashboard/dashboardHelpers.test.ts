import { describe, expect, it } from 'vitest';
import type { DashboardMediaResp, MediaActivityRecord } from '../../types/dashboard';
import { makeConfig } from '../../test/fixtures';
import {
  computeMediaMetrics,
  countActiveIntegrations,
  filterVisibleWall,
  formatActivitySecondaryLabel,
  formatDashboardBytes,
  sanitizeExternalHttpUrl,
  sanitizePosterUrl,
  toSafeNonNegativeInt,
} from './dashboardHelpers';

function makeMediaResp(overrides: Partial<DashboardMediaResp> = {}): DashboardMediaResp {
  return {
    emby_connected: true,
    emby_summaries: [
      {
        server_id: 'emby-1',
        server_name: 'Main Emby',
        public_host: 'https://emby.example.com',
        emby_server_uid: 'uid-1',
        movie_count: 120,
        series_count: 30,
        episode_count: 640,
        libraries: [
          { name: '电影', item_id: 'lib-1', locations: ['/media/movies'] },
          { name: '动漫', item_id: 'lib-2', locations: ['/media/anime'] },
          { name: '', item_id: 'lib-empty', locations: [] },
        ],
      },
      {
        server_id: 'emby-2',
        server_name: 'Backup Emby',
        public_host: 'https://emby2.example.com',
        emby_server_uid: 'uid-2',
        movie_count: 80,
        series_count: 15,
        episode_count: 210,
        libraries: [
          { name: '动漫', item_id: 'lib-2b', locations: ['/media/anime'] },
          { name: '剧集', item_id: 'lib-3', locations: ['/media/tv'] },
        ],
      },
    ],
    latest_items: [
      {
        server_id: 'emby-1',
        server_name: 'Main Emby',
        emby_server_uid: 'uid-1',
        item_id: 'item-1',
        name: 'Frieren',
        item_type: 'Series',
        library_id: 'lib-2',
        library_name: '动漫',
        date_created: '2026-05-01T10:00:00Z',
        has_primary_image: true,
      },
      {
        server_id: 'emby-1',
        server_name: 'Main Emby',
        emby_server_uid: 'uid-1',
        item_id: 'item-2',
        name: 'Dune',
        item_type: 'Movie',
        library_id: 'lib-1',
        library_name: '电影',
        date_created: '2026-05-01T09:00:00Z',
        has_primary_image: true,
      },
    ],
    recent_added: [],
    recent_deleted: [],
    today_added_count: 0,
    today_deleted_count: 0,
    ...overrides,
  };
}

describe('dashboardHelpers', () => {
  it('formats dashboard byte sizes and returns empty string for non-positive values', () => {
    expect(formatDashboardBytes(0)).toBe('');
    expect(formatDashboardBytes(1024)).toBe('1.0 KB');
    expect(formatDashboardBytes(1024 * 1024 * 2.5)).toBe('2.5 MB');
    expect(formatDashboardBytes(1024 ** 3 * 1.25)).toBe('1.3 GB');
    expect(formatDashboardBytes(1024 * 1024 * 512)).toBe('512 MB');
  });

  it('computes aggregated media metrics and deduplicates non-empty library names', () => {
    expect(computeMediaMetrics(null)).toEqual({
      totalSeries: 0,
      totalEpisodes: 0,
      totalMovies: 0,
      allLibraries: [],
    });

    const metrics = computeMediaMetrics(makeMediaResp());
    expect(metrics).toEqual({
      totalSeries: 45,
      totalEpisodes: 850,
      totalMovies: 200,
      allLibraries: ['电影', '动漫', '剧集'],
    });
  });

  it('filters visible poster wall items by selected library or ALL and deduplicates normalized titles', () => {
    const media = makeMediaResp({
      latest_items: [
        {
          server_id: 'emby-1',
          server_name: 'Main Emby',
          emby_server_uid: 'uid-1',
          item_id: 'item-1',
          name: 'Frieren',
          item_type: 'Series',
          year: 2023,
          library_id: 'lib-2',
          library_name: '动漫',
          date_created: '2026-05-01T10:00:00Z',
          has_primary_image: true,
        },
        {
          server_id: 'emby-1',
          server_name: 'Main Emby',
          emby_server_uid: 'uid-1',
          item_id: 'item-2',
          name: 'Dune (2021)',
          item_type: 'Movie',
          year: 2021,
          library_id: 'lib-1',
          library_name: '电影',
          date_created: '2026-05-01T09:00:00Z',
          has_primary_image: true,
        },
        {
          server_id: 'emby-2',
          server_name: 'Backup Emby',
          emby_server_uid: 'uid-2',
          item_id: 'item-2b',
          name: 'dune',
          item_type: 'movie',
          year: 2021,
          library_id: 'lib-1b',
          library_name: '电影',
          date_created: '2026-05-01T08:00:00Z',
          has_primary_image: true,
        },
        {
          server_id: 'emby-1',
          server_name: 'Main Emby',
          emby_server_uid: 'uid-1',
          item_id: 'item-punct-1',
          name: '!!! (2024)',
          item_type: 'Movie',
          year: 2024,
          library_id: 'lib-1',
          library_name: '电影',
          date_created: '2026-05-01T07:00:00Z',
          has_primary_image: false,
        },
        {
          server_id: 'emby-2',
          server_name: 'Backup Emby',
          emby_server_uid: 'uid-2',
          item_id: 'item-punct-2',
          name: '???',
          item_type: 'Movie',
          year: 2024,
          library_id: 'lib-1',
          library_name: '电影',
          date_created: '2026-05-01T06:00:00Z',
          has_primary_image: false,
        },
      ],
    });
    expect(filterVisibleWall(null, 'ALL')).toEqual([]);
    expect(filterVisibleWall(media, 'ALL').map((it) => it.item_id)).toEqual([
      'item-1',
      'item-2',
      'item-punct-1',
      'item-punct-2',
    ]);
    expect(filterVisibleWall(media, '动漫').map((it) => it.name)).toEqual(['Frieren']);
    expect(filterVisibleWall(media, '电影')).toHaveLength(4);
    expect(filterVisibleWall(media, '不存在')).toEqual([]);
  });

  it('counts only enabled integrations across emby, rclone, alist, and webhooks', () => {
    const cfg = makeConfig({
      emby_servers: [
        {
          id: 'e1',
          name: 'Emby 1',
          enabled: true,
          host: 'http://emby:8096',
          public_host: '',
          api_key: 'k',
          time_delay: 0,
          refresh_on_strm: true,
          refresh_on_metadata: true,
          refresh_on_wash: true,
          path_mappings: [],
        },
        {
          id: 'e2',
          name: 'Emby 2',
          enabled: false,
          host: 'http://emby2:8096',
          public_host: '',
          api_key: 'k',
          time_delay: 0,
          refresh_on_strm: true,
          refresh_on_metadata: true,
          refresh_on_wash: true,
          path_mappings: [],
        },
      ],
      rclone_targets: [
        {
          id: 'r1',
          name: 'Rclone 1',
          enabled: true,
          host: 'http://127.0.0.1:5572',
          endpoint: '/vfs/refresh',
          username: '',
          password: '',
          timeout_seconds: 10,
          wait_sync: false,
          mappings: [],
          regex_mappings: [],
        },
      ],
      alist_targets: [
        {
          id: 'a1',
          name: 'Alist 1',
          enabled: true,
          host: 'http://127.0.0.1:5244',
          token: 't',
          timeout_seconds: 10,
          mappings: [],
          regex_mappings: [],
        },
      ],
      outbound_webhooks: [
        {
          id: 'w1',
          name: 'WH 1',
          enabled: true,
          url: 'https://hooks.example.com',
          timeout_seconds: 10,
          secret: '',
          format: 'native_json',
          notify_unmatched: false,
          expand_folder_delete: false,
          headers: {},
          custom_body_template: '',
          path_mappings: [],
          regex_mappings: [],
        },
        {
          id: 'w2',
          name: 'WH 2',
          enabled: false,
          url: 'https://hooks2.example.com',
          timeout_seconds: 10,
          secret: '',
          format: 'native_json',
          notify_unmatched: false,
          expand_folder_delete: false,
          headers: {},
          custom_body_template: '',
          path_mappings: [],
          regex_mappings: [],
        },
      ],
    });

    expect(countActiveIntegrations(cfg)).toBe(4);
  });

  it('formats activity secondary label using MP release_summary first, with prefix-dedup and middle-ellipsis fallback', () => {
    const baseRec = (overrides: Partial<MediaActivityRecord>): MediaActivityRecord => ({
      id: 1,
      created_at: '2026-12-16T07:00:00Z',
      task_id: 't-1',
      task_name: '新番连载2',
      action: 'added',
      media_title: '学生会也有洞!',
      episode_label: 'S01E10 · 1080p',
      file_name: '学生会也有洞! S01E10 1080p.简繁内封.桜都字幕组.mkv',
      rel_path: '新番连载2/学生会也有洞! S01E10 1080p.简繁内封.桜都字幕组.mkv',
      file_size: 300_000_000,
      meta_gc_count: 0,
      ...overrides,
    });

    // Prefers backend MP/regex release_summary when available
    expect(
      formatActivitySecondaryLabel(baseRec({ release_summary: '简繁内封 · 桜都字幕组' }))
    ).toBe('简繁内封 · 桜都字幕组');

    // Fallback strips duplicate title + episode + resolution tokens when release_summary is absent
    expect(formatActivitySecondaryLabel(baseRec({ release_summary: null }))).toBe(
      '简繁内封.桜都字幕组'
    );

    // Preserves original filename when stripping removes everything except extension
    expect(
      formatActivitySecondaryLabel(
        baseRec({
          media_title: 'Frieren',
          episode_label: 'S01E01',
          file_name: 'Frieren.S01E01.mkv',
          release_summary: null,
        })
      )
    ).toBe('Frieren.S01E01.mkv');

    // Middle-truncates very long unparsed fallback names while keeping tail
    const longFallback = formatActivitySecondaryLabel(
      baseRec({
        media_title: 'Test',
        episode_label: '',
        file_name: '这是一个非常非常非常非常长而且没有任何模板规律的自定义特别篇终极剪辑版2026.mkv',
        release_summary: null,
      })
    );
    expect(longFallback).toContain('…');
    expect(longFallback.endsWith('终极剪辑版2026')).toBe(true);

    // Keeps directory name intact on folder_deleted and middle-truncates overly long directory names
    expect(
      formatActivitySecondaryLabel(
        baseRec({
          action: 'folder_deleted',
          media_title: '我的英雄学院',
          episode_label: '',
          file_name: 'Season 7',
          release_summary: null,
        })
      )
    ).toBe('Season 7');
    const longFolder = formatActivitySecondaryLabel(
      baseRec({
        action: 'folder_deleted',
        file_name: 'VeryLongSeriesDirectoryNameWithExtraSeasonMetadata2026',
        release_summary: null,
      })
    );
    expect(longFolder).toContain('…');
    expect(longFolder.endsWith('Metadata2026')).toBe(true);

    // Falls back to rel_path when file_name is empty, and returns empty string when both are empty
    expect(
      formatActivitySecondaryLabel(
        baseRec({
          media_title: '',
          episode_label: 'S02E05',
          file_name: '',
          rel_path: 'Anime/Special.Episode.mkv',
          release_summary: null,
        })
      )
    ).toBe('Anime/Special.Episode');
    expect(
      formatActivitySecondaryLabel(
        baseRec({
          file_name: '',
          rel_path: '',
          release_summary: '   ',
        })
      )
    ).toBe('');

    // Escapes regex metacharacters in episode_label safely
    expect(
      formatActivitySecondaryLabel(
        baseRec({
          media_title: 'Test',
          episode_label: 'S01E01 [1080p] (x265+AAC)',
          file_name: 'Test.S01E01.[1080p].(x265+AAC).SubGroup.mkv',
          release_summary: null,
        })
      )
    ).toBe('SubGroup');
  });

  it('handles non-finite/negative bytes and separates null-year vs dated poster wall entries', () => {
    expect(formatDashboardBytes(-100)).toBe('');
    expect(formatDashboardBytes(Number.NaN)).toBe('');
    expect(formatDashboardBytes(Number.POSITIVE_INFINITY)).toBe('');

    const media = makeMediaResp({
      emby_summaries: [],
      latest_items: [
        {
          server_id: 'emby-1',
          server_name: 'Main Emby',
          emby_server_uid: 'uid-1',
          item_id: 'no-year',
          name: 'Dune',
          item_type: 'Movie',
          year: null,
          library_id: 'lib-1',
          library_name: '电影',
          date_created: '2026-05-01T10:00:00Z',
          has_primary_image: true,
        },
        {
          server_id: 'emby-2',
          server_name: 'Backup Emby',
          emby_server_uid: 'uid-2',
          item_id: 'with-year',
          name: 'Dune',
          item_type: 'Movie',
          year: 2021,
          library_id: 'lib-1',
          library_name: '电影',
          date_created: '2026-05-01T09:00:00Z',
          has_primary_image: true,
        },
      ],
    });

    expect(computeMediaMetrics(media)).toEqual({
      totalSeries: 0,
      totalEpisodes: 0,
      totalMovies: 0,
      allLibraries: [],
    });
    expect(filterVisibleWall(media, 'ALL').map((item) => item.item_id)).toEqual([
      'no-year',
      'with-year',
    ]);
  });

  it('sanitizes counts and URLs and guards malformed media/config payloads', () => {
    expect(toSafeNonNegativeInt(42.9)).toBe(42);
    expect(toSafeNonNegativeInt(-5)).toBe(0);
    expect(toSafeNonNegativeInt(Number.NaN)).toBe(0);
    expect(toSafeNonNegativeInt(Number.POSITIVE_INFINITY)).toBe(0);
    expect(toSafeNonNegativeInt('10')).toBe(0);

    expect(sanitizeExternalHttpUrl('  https://emby.example.com/web  ')).toBe(
      'https://emby.example.com/web'
    );
    expect(sanitizeExternalHttpUrl('http://localhost:8096')).toBe('http://localhost:8096');
    expect(sanitizeExternalHttpUrl('javascript:alert(1)')).toBeUndefined();
    expect(sanitizeExternalHttpUrl('data:text/html,<script>')).toBeUndefined();
    expect(sanitizeExternalHttpUrl('   ')).toBeUndefined();
    expect(sanitizeExternalHttpUrl('/relative/path')).toBeUndefined();

    expect(sanitizePosterUrl('/api/poster/123.jpg')).toBe('/api/poster/123.jpg');
    expect(sanitizePosterUrl('  https://cdn.example.com/p.jpg  ')).toBe(
      'https://cdn.example.com/p.jpg'
    );
    expect(sanitizePosterUrl('//evil.example.com/p.jpg')).toBeUndefined();
    expect(sanitizePosterUrl('javascript:alert(1)')).toBeUndefined();
    expect(sanitizePosterUrl('   ')).toBeUndefined();

    const malformedMedia = {
      emby_connected: true,
      emby_summaries: [
        null,
        {
          server_id: 's1',
          server_name: 'Bad Counts',
          public_host: '',
          emby_server_uid: 'u1',
          movie_count: Number.NaN,
          series_count: -10,
          episode_count: Number.POSITIVE_INFINITY,
          libraries: [
            null,
            { name: '   ', item_id: 'l0', locations: [] },
            { name: ' 电影 ', item_id: 'l1', locations: [] },
          ],
        },
        {
          server_id: 's2',
          server_name: 'Valid',
          public_host: '',
          emby_server_uid: 'u2',
          movie_count: 4.8,
          series_count: 2,
          episode_count: 15,
          libraries: null,
        },
      ],
      latest_items: [
        null,
        {
          server_id: 's1',
          server_name: 'Main',
          emby_server_uid: 'u1',
          item_id: 'it-1',
          name: undefined,
          item_type: undefined,
          year: Number.NaN,
          library_id: 'l1',
          library_name: ' 电影 ',
          date_created: '',
          has_primary_image: false,
        },
      ],
      recent_added: [],
      recent_deleted: [],
      today_added_count: 0,
      today_deleted_count: 0,
    } as unknown as DashboardMediaResp;

    expect(computeMediaMetrics(malformedMedia)).toEqual({
      totalSeries: 2,
      totalEpisodes: 15,
      totalMovies: 4,
      allLibraries: ['电影'],
    });
    expect(filterVisibleWall(malformedMedia, 'ALL')).toHaveLength(1);
    expect(filterVisibleWall(malformedMedia, '电影')).toHaveLength(1);

    expect(countActiveIntegrations(null)).toBe(0);
    expect(
      countActiveIntegrations({
        ...makeConfig(),
        emby_servers: null,
        rclone_targets: undefined,
      } as unknown as ReturnType<typeof makeConfig>)
    ).toBe(0);
  });
});
