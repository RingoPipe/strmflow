import { describe, expect, it } from 'vitest';
import { makeTask } from '../../../test/fixtures';
import {
  createEmptyFolderMapping,
  removeFolderMappingAt,
  resolveMappingStrmPreview,
  switchTaskDrive,
  updateFolderMappingAt,
  updateLocalMountRoot,
} from './taskDirsHelpers';

describe('taskDirsHelpers', () => {
  it('creates an empty folder mapping', () => {
    expect(createEmptyFolderMapping()).toEqual({
      cloud_path: '',
      cloud_folder_id: '',
      strm_sub_dir: '',
      local_mount_path: '',
    });
  });

  it('preserves explicit mapping overrides when updating local_mount_root', () => {
    const task = makeTask({
      local_mount_root: '/mnt/legacy',
      folder_mappings: [
        {
          cloud_path: '/Anime',
          cloud_folder_id: 'fld-1',
          strm_sub_dir: 'Anime',
          local_mount_path: ' /mnt/legacy ',
        },
        {
          cloud_path: '/Movies',
          cloud_folder_id: 'fld-2',
          strm_sub_dir: 'Movies',
          local_mount_path: '/mnt/custom',
        },
      ],
    });

    const next = updateLocalMountRoot(task, '/mnt/new');
    expect(next.local_mount_root).toBe('/mnt/new');
    expect(next.folder_mappings?.[0]?.local_mount_path).toBe(' /mnt/legacy ');
    expect(next.folder_mappings?.[1]?.local_mount_path).toBe('/mnt/custom');
  });

  it('previews local STRM content and detects duplicate trailing segments', () => {
    const mapping = {
      cloud_path: '/ansgwrt/EMBY/Drama',
      cloud_folder_id: 'fld-drama',
      strm_sub_dir: '',
      local_mount_path: '',
    };
    const task = makeTask({
      strm_mode: 'local',
      local_mount_root: '/Y/Drama',
      folder_mappings: [mapping],
    });

    const dup = resolveMappingStrmPreview(task, 'ansgwrt', mapping);
    expect(dup.effectiveMountRoot).toBe('/Y/Drama/EMBY/Drama');
    expect(dup.previewContent).toBe('/Y/Drama/EMBY/Drama/示例剧集/S01E01.mkv');
    expect(dup.hasDuplicateTrailingSegment).toBe(true);
    expect(dup.suggestedMountPath).toBe('/Y/Drama');

    const explicit = resolveMappingStrmPreview(task, 'ansgwrt', {
      ...mapping,
      local_mount_path: '/Y/Drama',
    });
    expect(explicit.effectiveMountRoot).toBe('/Y/Drama');
    expect(explicit.previewContent).toBe('/Y/Drama/示例剧集/S01E01.mkv');
    expect(explicit.hasDuplicateTrailingSegment).toBe(false);
  });

  it('preserves folder_mappings when previous local_mount_root has no matching override', () => {
    const mappings = [
      {
        cloud_path: '/Movies',
        cloud_folder_id: 'fld-1',
        strm_sub_dir: '',
        local_mount_path: '/mnt/other',
      },
    ];
    const task = makeTask({ local_mount_root: '', folder_mappings: mappings });

    const next = updateLocalMountRoot(task, '/mnt/rclone');
    expect(next.local_mount_root).toBe('/mnt/rclone');
    expect(next.folder_mappings).toBe(mappings);

    const taskWithoutMappings = makeTask({ local_mount_root: '/mnt/old' });
    delete (taskWithoutMappings as { folder_mappings?: unknown }).folder_mappings;
    const nextUndefined = updateLocalMountRoot(taskWithoutMappings, '/mnt/new');
    expect(nextUndefined.local_mount_root).toBe('/mnt/new');
  });

  it('resets folder_mappings and cloud monitor root when switching drive', () => {
    const task = makeTask({
      drive_id: 'drv-1',
      cloud_monitor_path: '/Anime',
      cloud_monitor_folder_id: 'fld-1',
      folder_mappings: [
        {
          cloud_path: '/Anime',
          cloud_folder_id: 'fld-1',
          strm_sub_dir: 'Anime',
          local_mount_path: '',
        },
      ],
    });

    const next = switchTaskDrive(task, 'drv-2');
    expect(next.drive_id).toBe('drv-2');
    expect(next.folder_mappings).toEqual([]);
    expect(next.cloud_monitor_path).toBe('/');
    expect(next.cloud_monitor_folder_id).toBe('');
  });

  it('patches and removes folder mappings by index immutably', () => {
    const mappings = [
      {
        cloud_path: '/A',
        cloud_folder_id: 'id-a',
        strm_sub_dir: 'A',
        local_mount_path: '',
      },
      {
        cloud_path: '/B',
        cloud_folder_id: 'id-b',
        strm_sub_dir: 'B',
        local_mount_path: '',
      },
    ];

    const patched = updateFolderMappingAt(mappings, 0, { cloud_path: '/A2', cloud_folder_id: '' });
    expect(patched[0]).toMatchObject({ cloud_path: '/A2', cloud_folder_id: '', strm_sub_dir: 'A' });
    expect(mappings[0].cloud_path).toBe('/A');

    const removed = removeFolderMappingAt(patched, 0);
    expect(removed).toHaveLength(1);
    expect(removed[0].cloud_path).toBe('/B');
  });
});
