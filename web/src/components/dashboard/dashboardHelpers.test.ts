import { describe, expect, it } from 'vitest';
import type { DashboardMediaResp } from '../../types';
import { makeConfig, makeTask } from '../../test/fixtures';
import {
  computeMediaMetrics,
  countActiveIntegrations,
  filterVisibleWall,
  formatDashboardBytes,
  resolveTaskPaths,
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

  it('filters visible poster wall items by selected library or ALL', () => {
    const media = makeMediaResp();
    expect(filterVisibleWall(null, 'ALL')).toEqual([]);
    expect(filterVisibleWall(media, 'ALL')).toHaveLength(2);
    expect(filterVisibleWall(media, '动漫').map((it) => it.name)).toEqual(['Frieren']);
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

  it('resolves task source and destination paths from folder_mappings or task defaults', () => {
    const withSubDir = makeTask({
      cloud_monitor_path: '/Fallback',
      strm_output_dir: '/data/strm/',
      folder_mappings: [
        {
          cloud_path: '/Anime',
          cloud_folder_id: 'f-anime',
          strm_sub_dir: 'AnimeSub',
          local_mount_path: '/mnt/gd/Anime',
        },
      ],
    });
    expect(resolveTaskPaths(withSubDir)).toEqual({
      srcPath: '/Anime',
      dstPath: '/data/strm/AnimeSub',
    });

    const withoutMappings = makeTask({
      cloud_monitor_path: '/Movies',
      strm_output_dir: '/data/strm/Movies',
      folder_mappings: [],
    });
    expect(resolveTaskPaths(withoutMappings)).toEqual({
      srcPath: '/Movies',
      dstPath: '/data/strm/Movies',
    });
  });
});
