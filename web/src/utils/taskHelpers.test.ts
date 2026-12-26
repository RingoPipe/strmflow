import { describe, expect, it } from 'vitest';
import {
  countWritableAccountsForDrive,
  createEmptyTask,
  hasLocalMountTarget,
  previewStrmLine,
} from './taskHelpers';
import { encodeUrlPathPreservingSlashes } from './task-helpers/strmUrlEncoding';
import { makeAccount, makeConfig, makeDrive, makePool, makeTask } from '../test/fixtures';

describe('createEmptyTask', () => {
  it('applies strm_defaults and derives task name from preset mappings', () => {
    const cfg = makeConfig({
      strm_defaults: {
        default_strm_output_root: '/custom/strm',
        default_strm_mode: 'local',
        default_cloud_link_type: 'alist',
        default_cloud_base_url: 'http://alist:5244',
        default_cloud_url_suffix: '?sign=abc',
        default_strm_exts: '.mkv',
        default_meta_exts: '.nfo',
        default_upload_whitelist: '.nfo',
        default_min_video_size_mb: 50,
        default_exclude_keywords: 'trailer',
      },
    });

    const empty = createEmptyTask(cfg, 'drv-1');
    expect(empty.name).toBe('新建同步任务');
    expect(empty.strm_output_dir).toBe('/custom/strm');
    expect(empty.strm_mode).toBe('local');
    expect(empty.cloud_link_type).toBe('alist');
    expect(empty.min_video_size_mb).toBe(50);

    const single = createEmptyTask(cfg, 'drv-1', [
      {
        cloud_path: '/Anime',
        cloud_folder_id: 'f-anime',
        strm_sub_dir: 'Anime',
        local_mount_path: '',
      },
    ]);
    expect(single.name).toBe('Anime');
    expect(single.cloud_monitor_path).toBe('/Anime');
    expect(single.cloud_monitor_folder_id).toBe('f-anime');

    const multi = createEmptyTask(cfg, 'drv-1', [
      { cloud_path: '/A', cloud_folder_id: 'fa', strm_sub_dir: 'A', local_mount_path: '' },
      { cloud_path: '/B', cloud_folder_id: 'fb', strm_sub_dir: 'B', local_mount_path: '' },
    ]);
    expect(multi.name).toBe('多目录同步 (2)');
  });

  it('uses built-in defaults when strm_defaults fields are omitted or empty', () => {
    const cfg = makeConfig({
      strm_defaults: {
        default_strm_output_root: '',
        default_strm_mode: '' as unknown as 'cloud',
        default_cloud_link_type: '' as unknown as 'cd2',
        default_cloud_base_url: '',
        default_cloud_url_suffix: '',
        default_strm_exts: '',
        default_meta_exts: '',
        default_upload_whitelist: '',
        default_min_video_size_mb: undefined as unknown as number,
        default_exclude_keywords: undefined as unknown as string,
      },
    });

    const singleUnnamed = createEmptyTask(cfg, '', [
      { cloud_path: '', cloud_folder_id: '', strm_sub_dir: '', local_mount_path: '' },
    ]);
    expect(singleUnnamed.name).toBe('同步任务');
    expect(singleUnnamed.cloud_monitor_path).toBe('/');
    expect(singleUnnamed.strm_output_dir).toBe('./strm_output');
    expect(singleUnnamed.strm_mode).toBe('cloud');
    expect(singleUnnamed.cloud_link_type).toBe('cd2');
    expect(singleUnnamed.cloud_base_url).toBe('http://127.0.0.1:19798');
    expect(singleUnnamed.min_video_size_mb).toBe(10);
    expect(singleUnnamed.exclude_keywords).toBe('sample;预告;@eaDir');
    expect(singleUnnamed.max_meta_size_mb).toBe(100);
    expect(singleUnnamed.oversized_meta_approval_enabled).toBe(true);
    expect(singleUnnamed.circuit_breaker_enabled).toBe(true);
  });

  it('configures OpenList defaults when selectedDrive is an OpenList drive', () => {
    const baseDefaults = {
      default_strm_output_root: '/strm',
      default_strm_mode: 'local' as const,
      default_cloud_link_type: 'cd2' as const,
      default_cloud_base_url: 'http://fallback-host:5244',
      default_cloud_url_suffix: '',
      default_strm_exts: '.mkv',
      default_meta_exts: '.nfo',
      default_upload_whitelist: '.nfo',
      default_min_video_size_mb: 10,
      default_exclude_keywords: '',
    };
    const cfg = makeConfig({
      strm_defaults: baseDefaults,
    });

    const openListWithHost = makeDrive({
      drive_id: 'drv-ol-1',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({ host: 'https://openlist.local:5244' }),
    });
    const taskWithHost = createEmptyTask(cfg, 'drv-ol-1', [], openListWithHost);
    expect(taskWithHost.realtime_webhook_enabled).toBe(false);
    expect(taskWithHost.poll_interval_seconds).toBe(0);
    expect(taskWithHost.strm_mode).toBe('cloud');
    expect(taskWithHost.cloud_link_type).toBe('alist');
    expect(taskWithHost.cloud_base_url).toBe('https://openlist.local:5244');

    const openListNoHost = makeDrive({
      drive_id: 'drv-ol-2',
      provider_type: 'open_list',
      provider_config_json: '{}',
    });
    const taskFallbackDef = createEmptyTask(cfg, 'drv-ol-2', [], openListNoHost);
    expect(taskFallbackDef.cloud_base_url).toBe('http://fallback-host:5244');

    const openListWhitespaceHost = makeDrive({
      drive_id: 'drv-ol-ws',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({ host: '   ' }),
    });
    expect(createEmptyTask(cfg, 'drv-ol-ws', [], openListWhitespaceHost).cloud_base_url).toBe(
      'http://fallback-host:5244'
    );

    const cfgNoDefaultUrl = makeConfig({
      strm_defaults: {
        ...baseDefaults,
        default_cloud_base_url: '',
      },
    });
    const taskFallbackBuiltIn = createEmptyTask(cfgNoDefaultUrl, 'drv-ol-2', [], openListNoHost);
    expect(taskFallbackBuiltIn.cloud_base_url).toBe('http://127.0.0.1:19798');

    const googleDrive = makeDrive({ drive_id: 'drv-gd', provider_type: 'google_drive' });
    const gdTask = createEmptyTask(cfg, 'drv-gd', [], googleDrive);
    expect(gdTask.realtime_webhook_enabled).toBe(true);
    expect(gdTask.poll_interval_seconds).toBe(300);
    expect(gdTask.strm_mode).toBe('local');
    expect(gdTask.cloud_link_type).toBe('cd2');
  });
});

describe('countWritableAccountsForDrive', () => {
  it('returns 1 when drive is undefined', () => {
    expect(countWritableAccountsForDrive(undefined, [], [])).toBe(1);
  });

  it('counts enabled non-readonly accounts in the bound pool first', () => {
    const accounts = [
      makeAccount({ id: 'sa-1', enabled: true, read_only_lock: false }),
      makeAccount({ id: 'sa-2', enabled: true, read_only_lock: true }),
      makeAccount({ id: 'sa-3', enabled: false, read_only_lock: false }),
      makeAccount({ id: 'sa-4', enabled: true, read_only_lock: false }),
    ];
    const pools = [makePool({ id: 'pool-1', account_ids: ['sa-1', 'sa-2', 'sa-3', 'sa-4'] })];
    const drv = makeDrive({ pool_id: 'pool-1', account_id: 'sa-2' });

    expect(countWritableAccountsForDrive(drv, pools, accounts)).toBe(2);
  });

  it('falls back to primary account when pool has zero writable members or is unbound', () => {
    const accounts = [
      makeAccount({ id: 'sa-ro', enabled: true, read_only_lock: true }),
      makeAccount({ id: 'acc-rw', enabled: true, read_only_lock: false }),
    ];
    const pools = [makePool({ id: 'pool-ro', account_ids: ['sa-ro'] })];

    const drvFallback = makeDrive({ pool_id: 'pool-ro', account_id: 'acc-rw' });
    expect(countWritableAccountsForDrive(drvFallback, pools, accounts)).toBe(1);

    const drvReadOnly = makeDrive({ pool_id: undefined, account_id: 'sa-ro' });
    expect(countWritableAccountsForDrive(drvReadOnly, pools, accounts)).toBe(0);
  });
});

describe('previewStrmLine', () => {
  it('formats local mount path trimming trailing slashes', () => {
    const task = makeTask({
      strm_mode: 'local',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'f1',
          strm_sub_dir: '',
          local_mount_path: '/mnt/gd/Movies///',
        },
      ],
    });
    expect(previewStrmLine(task)).toBe('/mnt/gd/Movies/Show/Season 1/S01E01.mkv');
  });

  it('formats cd2, alist, fastemby_redia, and custom cloud URLs matching backend build_strm_content', () => {
    const cd2 = makeTask({
      strm_mode: 'cloud',
      cloud_link_type: 'cd2',
      cloud_base_url: 'http://127.0.0.1:19798/',
      cloud_url_suffix: '',
      folder_mappings: [
        { cloud_path: '/My Drive/', cloud_folder_id: 'f1', strm_sub_dir: '', local_mount_path: '' },
      ],
    });
    expect(previewStrmLine(cd2)).toBe(
      'http://127.0.0.1:19798/static/http/127.0.0.1:19798/False/%2FMy%20Drive%2FShow%2FSeason%201%2FS01E01.mkv'
    );

    const alist = makeTask({
      strm_mode: 'cloud',
      cloud_link_type: 'alist',
      cloud_base_url: 'https://alist.example.com/',
      cloud_url_suffix: '/p/raw/',
      folder_mappings: [],
      cloud_monitor_path: '/',
    });
    expect(previewStrmLine(alist)).toBe(
      'https://alist.example.com/p/raw/Show/Season%201/S01E01.mkv'
    );

    const fastemby = makeTask({
      strm_mode: 'cloud',
      cloud_link_type: 'fastemby_redia',
      cloud_base_url: 'http://10.0.0.5:9025/',
      cloud_url_suffix: 'api/v1/drive/gd_helper/',
      strm_strip_prefix: '/gdshare',
      folder_mappings: [
        {
          cloud_path: '/gdshare/TV',
          cloud_folder_id: 'f2',
          strm_sub_dir: '',
          local_mount_path: '',
        },
      ],
    });
    expect(previewStrmLine(fastemby)).toBe(
      'http://10.0.0.5:9025/api/v1/drive/gd_helper/TV/Show/Season%201/S01E01.mkv'
    );

    const custom = makeTask({
      strm_mode: 'cloud',
      cloud_link_type: 'custom',
      cloud_base_url: 'https://cdn.example.com',
      cloud_url_suffix: '/stream/v2/',
      folder_mappings: [
        { cloud_path: '/TV', cloud_folder_id: 'f2', strm_sub_dir: '', local_mount_path: '' },
      ],
    });
    expect(previewStrmLine(custom)).toBe(
      'https://cdn.example.com/stream/v2/TV/Show/Season%201/S01E01.mkv'
    );

    const customNoSuffix = makeTask({
      strm_mode: 'cloud',
      cloud_link_type: 'custom',
      cloud_base_url: 'https://cdn.example.com/',
      cloud_url_suffix: '',
      strm_strip_prefix: '/TV/',
      folder_mappings: [
        { cloud_path: '/TV', cloud_folder_id: 'f2', strm_sub_dir: '', local_mount_path: '' },
      ],
    });
    expect(previewStrmLine(customNoSuffix)).toBe(
      'https://cdn.example.com/Show/Season%201/S01E01.mkv'
    );
  });

  it('preserves Windows backslash separators in local mount mode', () => {
    const task = makeTask({
      strm_mode: 'local',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'f1',
          strm_sub_dir: '',
          local_mount_path: 'D:\\Media\\GD\\',
        },
      ],
    });
    expect(previewStrmLine(task)).toBe('D:\\Media\\GD\\Show\\Season 1\\S01E01.mkv');
  });

  it('falls back to local_mount_root when mapping local_mount_path is empty or whitespace on Unix and Windows', () => {
    const unixFallback = makeTask({
      strm_mode: 'local',
      local_mount_root: ' /mnt/rclone/new-gd/ ',
      folder_mappings: [
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'f1',
          strm_sub_dir: '',
          local_mount_path: '   ',
        },
      ],
    });
    expect(previewStrmLine(unixFallback)).toBe('/mnt/rclone/new-gd/Show/Season 1/S01E01.mkv');

    const windowsFallback = makeTask({
      strm_mode: 'local',
      local_mount_root: 'E:\\Rclone\\Anime\\',
      folder_mappings: [
        {
          cloud_path: '/Anime',
          cloud_folder_id: 'f2',
          strm_sub_dir: '',
          local_mount_path: '',
        },
      ],
    });
    expect(previewStrmLine(windowsFallback)).toBe('E:\\Rclone\\Anime\\Show\\Season 1\\S01E01.mkv');
  });

  it('handles default fallbacks for local root, cd2 custom suffix, and alist suffixes', () => {
    const localDefault = makeTask({
      strm_mode: 'local',
      local_mount_root: '',
      folder_mappings: [],
    });
    expect(previewStrmLine(localDefault)).toBe('/mnt/rclone/gd/Show/Season 1/S01E01.mkv');

    const cd2CustomSuffix = makeTask({
      strm_mode: 'cloud',
      cloud_link_type: 'cd2',
      cloud_base_url: '',
      cloud_url_suffix: 'custom/prefix',
      folder_mappings: [],
      cloud_monitor_path: '',
    });
    expect(previewStrmLine(cd2CustomSuffix)).toBe(
      'http://127.0.0.1:19798/custom/prefix/%2FShow%2FSeason%201%2FS01E01.mkv'
    );

    const alistDefault = makeTask({
      strm_mode: 'cloud',
      cloud_link_type: 'alist',
      cloud_base_url: 'https://alist.example.com',
      cloud_url_suffix: '',
      folder_mappings: [],
      cloud_monitor_path: '/Movies',
    });
    expect(previewStrmLine(alistDefault)).toBe(
      'https://alist.example.com/d/Movies/Show/Season%201/S01E01.mkv'
    );

    const alistSlashless = makeTask({
      strm_mode: 'cloud',
      cloud_link_type: 'alist',
      cloud_base_url: 'https://alist.example.com',
      cloud_url_suffix: 'raw/files/',
      folder_mappings: [],
      cloud_monitor_path: '/Movies',
    });
    expect(previewStrmLine(alistSlashless)).toBe(
      'https://alist.example.com/raw/files/Movies/Show/Season%201/S01E01.mkv'
    );

    const whitespaceBase = makeTask({
      strm_mode: 'cloud',
      cloud_link_type: 'alist',
      cloud_base_url: '   ',
      cloud_url_suffix: '',
      folder_mappings: [],
      cloud_monitor_path: '/Movies',
    });
    expect(previewStrmLine(whitespaceBase)).toBe(
      'http://127.0.0.1:19798/d/Movies/Show/Season%201/S01E01.mkv'
    );
  });
});

describe('hasLocalMountTarget', () => {
  it('returns true when task-level local_mount_root is non-empty', () => {
    expect(
      hasLocalMountTarget({
        local_mount_root: '/mnt/rclone/gd',
        folder_mappings: [],
      })
    ).toBe(true);
    expect(
      hasLocalMountTarget({
        local_mount_root: '  /mnt/rclone/gd  ',
        folder_mappings: undefined,
      })
    ).toBe(true);
  });

  it('returns true when any folder mapping defines a non-empty local_mount_path', () => {
    expect(
      hasLocalMountTarget({
        local_mount_root: '',
        folder_mappings: [
          {
            cloud_path: '/Movies',
            cloud_folder_id: 'f1',
            strm_sub_dir: 'movies',
            local_mount_path: '',
          },
          {
            cloud_path: '/TV',
            cloud_folder_id: 'f2',
            strm_sub_dir: 'tv',
            local_mount_path: ' /mnt/rclone/tv ',
          },
        ],
      })
    ).toBe(true);
  });

  it('returns false for whitespace-only values and missing or empty mappings', () => {
    expect(
      hasLocalMountTarget({
        local_mount_root: '   ',
        folder_mappings: undefined,
      })
    ).toBe(false);
    expect(
      hasLocalMountTarget({
        local_mount_root: '',
        folder_mappings: [],
      })
    ).toBe(false);
    expect(
      hasLocalMountTarget({
        local_mount_root: '  \t ',
        folder_mappings: [
          {
            cloud_path: '/Movies',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '   ',
          },
        ],
      })
    ).toBe(false);
  });
});

describe('encodeUrlPathPreservingSlashes', () => {
  it('encodes relative paths without leading slash and normalizes backslashes', () => {
    expect(encodeUrlPathPreservingSlashes('Shows\\Season 1\\Ep [01].mkv')).toBe(
      'Shows/Season%201/Ep%20%5B01%5D.mkv'
    );
    expect(encodeUrlPathPreservingSlashes('/Movies//Dune #1.mkv')).toBe('/Movies/Dune%20%231.mkv');
    expect(encodeUrlPathPreservingSlashes('/番剧/第01集\t?.mkv')).toBe(
      '/%E7%95%AA%E5%89%A7/%E7%AC%AC01%E9%9B%86%09%3F.mkv'
    );
  });
});
