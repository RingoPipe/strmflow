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

    it('falls back to legacy monitor fields when folder_mappings is empty', () => {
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
          local_mount_path: '/mnt/rclone/Shows',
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
  });
});
