import { describe, expect, it } from 'vitest';
import { makeDrive, makeTask } from '../../../test/fixtures';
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

    // Windows backslash root + relative cloud path without drive prefix.
    const winMapping = {
      cloud_path: 'Movies/4K',
      cloud_folder_id: 'f-win',
      strm_sub_dir: '',
      local_mount_path: '',
    };
    const winTask = makeTask({
      strm_mode: 'local',
      local_mount_root: 'Z:\\gdrive\\',
      folder_mappings: [winMapping],
    });
    const winPreview = resolveMappingStrmPreview(winTask, 'Media', winMapping);
    expect(winPreview.effectiveMountRoot).toBe('Z:\\gdrive\\Movies\\4K');
    expect(winPreview.previewContent).toBe('Z:\\gdrive\\Movies\\4K\\示例剧集\\S01E01.mkv');
    expect(winPreview.hasDuplicateTrailingSegment).toBe(false);

    // Drive root mapping & empty cloud_path keep local_mount_root directly.
    const driveRootPreview = resolveMappingStrmPreview(task, 'ansgwrt', {
      cloud_path: '/ansgwrt',
      cloud_folder_id: '',
      strm_sub_dir: '',
      local_mount_path: '',
    });
    expect(driveRootPreview.effectiveMountRoot).toBe('/Y/Drama');
    expect(driveRootPreview.hasDuplicateTrailingSegment).toBe(false);

    const emptyCloudPreview = resolveMappingStrmPreview(task, 'ansgwrt', {
      cloud_path: '',
      cloud_folder_id: '',
      strm_sub_dir: '',
      local_mount_path: '',
    });
    expect(emptyCloudPreview.effectiveMountRoot).toBe('/Y/Drama');

    // Empty driveName (local-only task) and empty folder_mappings / empty mount root branches.
    const localOnlyPreview = resolveMappingStrmPreview(task, '', {
      cloud_path: '/Movies',
      cloud_folder_id: '',
      strm_sub_dir: '',
      local_mount_path: '',
    });
    expect(localOnlyPreview.effectiveMountRoot).toBe('/Y/Drama/Movies');

    const localOnlyRootPreview = resolveMappingStrmPreview(task, '', {
      cloud_path: '',
      cloud_folder_id: '',
      strm_sub_dir: '',
      local_mount_path: '',
    });
    expect(localOnlyRootPreview.effectiveMountRoot).toBe('/Y/Drama');

    const emptyMappingsTask = makeTask({
      strm_mode: 'local',
      local_mount_root: '',
      folder_mappings: [],
    });
    const emptyPreview = resolveMappingStrmPreview(emptyMappingsTask, 'ansgwrt', {
      cloud_path: '/Movies',
      cloud_folder_id: '',
      strm_sub_dir: '',
      local_mount_path: '',
    });
    expect(emptyPreview.effectiveMountRoot).toBe('');
    expect(emptyPreview.previewContent).toBe('');

    const undefinedMappingsTask = makeTask({ strm_mode: 'local', local_mount_root: '/Y/Movies' });
    delete (undefinedMappingsTask as { folder_mappings?: unknown }).folder_mappings;
    const undefinedMappingsPreview = resolveMappingStrmPreview(undefinedMappingsTask, 'ansgwrt', {
      cloud_path: '/Movies',
      cloud_folder_id: '',
      strm_sub_dir: '',
      local_mount_path: '',
    });
    expect(undefinedMappingsPreview.effectiveMountRoot).toBe('/Y/Movies');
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

    const openListDrive = makeDrive({
      drive_id: 'drv-ol',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({ host: 'https://alist.example.com' }),
    });
    const nextOlEmptyUrl = switchTaskDrive(
      makeTask({ cloud_base_url: '' }),
      'drv-ol',
      openListDrive
    );
    expect(nextOlEmptyUrl).toMatchObject({
      strm_mode: 'cloud',
      cloud_link_type: 'alist',
      cloud_base_url: 'https://alist.example.com',
      poll_interval_seconds: 0,
      realtime_webhook_enabled: false,
    });
    const nextOlKeepUrl = switchTaskDrive(
      makeTask({ cloud_base_url: 'https://custom.example.com' }),
      'drv-ol',
      openListDrive
    );
    expect(nextOlKeepUrl.cloud_base_url).toBe('https://custom.example.com');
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

    expect(updateFolderMappingAt(mappings, -1, { cloud_path: '/X' })).toBe(mappings);
    expect(updateFolderMappingAt(mappings, 9, { cloud_path: '/X' })).toBe(mappings);

    const patched = updateFolderMappingAt(mappings, 0, { cloud_path: '/A2', cloud_folder_id: '' });
    expect(patched[0]).toMatchObject({ cloud_path: '/A2', cloud_folder_id: '', strm_sub_dir: 'A' });
    expect(mappings[0].cloud_path).toBe('/A');

    const removed = removeFolderMappingAt(patched, 0);
    expect(removed).toHaveLength(1);
    expect(removed[0].cloud_path).toBe('/B');

    expect(updateFolderMappingAt(mappings, -1, { cloud_path: '/X' })).toBe(mappings);
    expect(updateFolderMappingAt(mappings, 99, { cloud_path: '/X' })).toBe(mappings);
  });

  it('resolves STRM preview across empty roots, Windows paths, blank drive names, and OpenList switch', () => {
    const baseMapping = {
      cloud_path: '/Movies',
      cloud_folder_id: 'fld-movies',
      strm_sub_dir: '',
      local_mount_path: '',
    };

    const noBase = resolveMappingStrmPreview(
      makeTask({ local_mount_root: '', folder_mappings: [baseMapping] }),
      'MyDrive',
      baseMapping
    );
    expect(noBase).toEqual({
      effectiveMountRoot: '',
      previewContent: '',
      hasDuplicateTrailingSegment: false,
      suggestedMountPath: '',
    });

    const noMappings = resolveMappingStrmPreview(
      makeTask({ local_mount_root: '/mnt/root', folder_mappings: [] }),
      'MyDrive',
      baseMapping
    );
    expect(noMappings.effectiveMountRoot).toBe('/mnt/root');
    expect(noMappings.previewContent).toBe('/mnt/root/示例剧集/S01E01.mkv');

    const rootOnly = resolveMappingStrmPreview(
      makeTask({ local_mount_root: '/mnt/root', folder_mappings: [baseMapping] }),
      'MyDrive',
      { ...baseMapping, cloud_path: '' }
    );
    expect(rootOnly.effectiveMountRoot).toBe('/mnt/root');
    expect(rootOnly.hasDuplicateTrailingSegment).toBe(false);

    const driveNameOnly = resolveMappingStrmPreview(
      makeTask({ local_mount_root: '/mnt/root', folder_mappings: [baseMapping] }),
      'MyDrive',
      { ...baseMapping, cloud_path: '/MyDrive' }
    );
    expect(driveNameOnly.effectiveMountRoot).toBe('/mnt/root');

    const blankDriveWithPath = resolveMappingStrmPreview(
      makeTask({ local_mount_root: '/mnt/root', folder_mappings: [baseMapping] }),
      '',
      { ...baseMapping, cloud_path: 'Series/SciFi' }
    );
    expect(blankDriveWithPath.effectiveMountRoot).toBe('/mnt/root/Series/SciFi');
    expect(blankDriveWithPath.hasDuplicateTrailingSegment).toBe(false);

    const blankDriveBlankPath = resolveMappingStrmPreview(
      makeTask({ local_mount_root: '/mnt/root', folder_mappings: [baseMapping] }),
      '',
      { ...baseMapping, cloud_path: '' }
    );
    expect(blankDriveBlankPath.effectiveMountRoot).toBe('/mnt/root');

    const windowsPreview = resolveMappingStrmPreview(
      makeTask({ local_mount_root: 'Z:\\Media\\Drama\\', folder_mappings: [baseMapping] }),
      'MyDrive',
      { ...baseMapping, cloud_path: '/EMBY/Drama' }
    );
    expect(windowsPreview.effectiveMountRoot).toBe('Z:\\Media\\Drama\\EMBY\\Drama');
    expect(windowsPreview.previewContent).toBe(
      'Z:\\Media\\Drama\\EMBY\\Drama\\示例剧集\\S01E01.mkv'
    );
    expect(windowsPreview.hasDuplicateTrailingSegment).toBe(true);

    const openListDrive = makeDrive({
      drive_id: 'ol-1',
      provider_type: 'open_list',
      provider_config_json: JSON.stringify({ host: 'https://ol.example.com', root_path: '/Media' }),
    });
    const switchedEmptyUrl = switchTaskDrive(
      makeTask({ cloud_base_url: '' }),
      'ol-1',
      openListDrive
    );
    expect(switchedEmptyUrl).toMatchObject({
      drive_id: 'ol-1',
      strm_mode: 'cloud',
      cloud_link_type: 'alist',
      cloud_base_url: 'https://ol.example.com',
      poll_interval_seconds: 0,
      realtime_webhook_enabled: false,
    });

    const switchedCustomUrl = switchTaskDrive(
      makeTask({ cloud_base_url: 'https://custom.example.com' }),
      'ol-1',
      openListDrive
    );
    expect(switchedCustomUrl.cloud_base_url).toBe('https://custom.example.com');
  });
});
