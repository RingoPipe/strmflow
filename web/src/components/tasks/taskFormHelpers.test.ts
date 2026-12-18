import { describe, expect, it } from 'vitest';
import { makeAccount, makeDrive, makePool, makeTask } from '../../test/fixtures';
import {
  countWritableAccountsForDrive,
  getEffectiveMappings,
  previewStrmLine,
} from './taskFormHelpers';

describe('taskFormHelpers', () => {
  describe('getEffectiveMappings', () => {
    it('returns folder_mappings directly when non-empty', () => {
      const task = makeTask({
        folder_mappings: [
          {
            cloud_path: '/Anime/2026',
            cloud_folder_id: 'fld-anime',
            strm_sub_dir: 'Anime2026',
            local_mount_path: '/mnt/gd/Anime/2026',
          },
          {
            cloud_path: '/Movies',
            cloud_folder_id: 'fld-movies',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
      });

      expect(getEffectiveMappings(task)).toEqual(task.folder_mappings);
    });

    it('falls back to legacy monitor fields without backfilling local_mount_path when folder_mappings is empty', () => {
      const task = makeTask({
        folder_mappings: [],
        cloud_monitor_path: '/Shows',
        cloud_monitor_folder_id: 'fld-shows',
        local_mount_root: '/mnt/rclone/Shows',
      });

      expect(getEffectiveMappings(task)).toEqual([
        {
          cloud_path: '/Shows',
          cloud_folder_id: 'fld-shows',
          strm_sub_dir: '',
          local_mount_path: '',
        },
      ]);
    });

    it('defaults cloud_path to "/" and other fields to empty strings when legacy fields are blank', () => {
      const task = makeTask({
        folder_mappings: [],
        cloud_monitor_path: '',
        cloud_monitor_folder_id: '',
        local_mount_root: '',
      });

      expect(getEffectiveMappings(task)).toEqual([
        {
          cloud_path: '/',
          cloud_folder_id: '',
          strm_sub_dir: '',
          local_mount_path: '',
        },
      ]);
    });
  });

  describe('re-exported task helpers', () => {
    it('re-exports countWritableAccountsForDrive', () => {
      const pool = makePool({ id: 'pool-a', account_ids: ['sa-1', 'sa-2', 'sa-3'] });
      const drive = makeDrive({ pool_id: 'pool-a', account_id: 'sa-1' });
      const accounts = [
        makeAccount({ id: 'sa-1', enabled: true, read_only_lock: false }),
        makeAccount({ id: 'sa-2', enabled: true, read_only_lock: true }),
        makeAccount({ id: 'sa-3', enabled: false, read_only_lock: false }),
      ];

      expect(countWritableAccountsForDrive(drive, [pool], accounts)).toBe(1);
    });

    it('re-exports previewStrmLine', () => {
      const localTask = makeTask({
        strm_mode: 'local',
        folder_mappings: [],
        local_mount_root: '/mnt/rclone/gd/',
      });
      expect(previewStrmLine(localTask)).toBe('/mnt/rclone/gd/Show/Season 1/S01E01.mkv');
    });

    it('matches backend build_strm_content across all CloudLinkType modes, custom suffixes, and strm_strip_prefix', () => {
      const cd2Default = makeTask({
        strm_mode: 'cloud',
        cloud_link_type: 'cd2',
        cloud_base_url: 'http://192.168.1.10:19798/',
        cloud_url_suffix: '',
        strm_strip_prefix: '/gdshare',
        folder_mappings: [
          {
            cloud_path: '/gdshare/Anime #01',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
      });
      expect(previewStrmLine(cd2Default)).toBe(
        'http://192.168.1.10:19798/static/http/192.168.1.10:19798/False/%2FAnime%20%2301%2FShow%2FSeason%201%2FS01E01.mkv'
      );

      const cd2Custom = makeTask({
        strm_mode: 'cloud',
        cloud_link_type: 'cd2',
        cloud_base_url: 'http://192.168.1.10:19798',
        cloud_url_suffix: 'custom/cd2',
        strm_strip_prefix: '/gdshare',
        folder_mappings: [
          {
            cloud_path: '/gdshare/Anime',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
      });
      expect(previewStrmLine(cd2Custom)).toBe(
        'http://192.168.1.10:19798/custom/cd2/%2FAnime%2FShow%2FSeason%201%2FS01E01.mkv'
      );

      const alistDefault = makeTask({
        strm_mode: 'cloud',
        cloud_link_type: 'alist',
        cloud_base_url: 'http://192.168.1.10:5244',
        cloud_url_suffix: '/d/',
        strm_strip_prefix: '',
        folder_mappings: [
          {
            cloud_path: '/pilipili/工作细胞 #01?特别篇 100%',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
      });
      expect(previewStrmLine(alistDefault)).toBe(
        'http://192.168.1.10:5244/d/pilipili/%E5%B7%A5%E4%BD%9C%E7%BB%86%E8%83%9E%20%2301%3F%E7%89%B9%E5%88%AB%E7%AF%87%20100%25/Show/Season%201/S01E01.mkv'
      );

      const alistCustom = makeTask({
        strm_mode: 'cloud',
        cloud_link_type: 'alist',
        cloud_base_url: 'https://alist.example.com/',
        cloud_url_suffix: 'p/openlist/',
        strm_strip_prefix: '/drive',
        folder_mappings: [
          {
            cloud_path: '/drive/Movies',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
      });
      expect(previewStrmLine(alistCustom)).toBe(
        'https://alist.example.com/p/openlist/Movies/Show/Season%201/S01E01.mkv'
      );

      const fastemby = makeTask({
        strm_mode: 'cloud',
        cloud_link_type: 'fastemby_redia',
        cloud_base_url: 'http://10.0.0.2:9025',
        cloud_url_suffix: '/api/v1/drive/gd_helper/',
        strm_strip_prefix: '/gd',
        folder_mappings: [
          {
            cloud_path: '/gd/Series',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
      });
      expect(previewStrmLine(fastemby)).toBe(
        'http://10.0.0.2:9025/api/v1/drive/gd_helper/Series/Show/Season%201/S01E01.mkv'
      );

      const custom = makeTask({
        strm_mode: 'cloud',
        cloud_link_type: 'custom',
        cloud_base_url: 'https://cdn.example.com/',
        cloud_url_suffix: 'stream/v2/',
        strm_strip_prefix: '/root',
        folder_mappings: [
          {
            cloud_path: '/root/Drama [2160p]',
            cloud_folder_id: 'f1',
            strm_sub_dir: '',
            local_mount_path: '',
          },
        ],
      });
      expect(previewStrmLine(custom)).toBe(
        'https://cdn.example.com/stream/v2/Drama%20%5B2160p%5D/Show/Season%201/S01E01.mkv'
      );
    });
  });
});
