import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { makeTask } from '../../../../test/fixtures';
import type { SyncCloudState } from '../useSyncCloudModal';
import { SyncCloudMetaSection } from './SyncCloudMetaSection';
import { SyncCloudTargetSection } from './SyncCloudTargetSection';

function makeSyncState(overrides: Partial<SyncCloudState> = {}): SyncCloudState {
  return {
    preset: 'standard',
    taskId: '',
    outputDir: '/Media/strm',
    localMountRoot: '',
    strmMode: 'local',
    cloudLinkType: 'cd2',
    cloudBaseUrl: '',
    cloudUrlSuffix: '',
    strmStripPrefix: '',
    strmExts: '.mkv,.mp4',
    minVideoSizeMb: 5,
    excludeKeywords: '',
    skipBdmv: true,
    forceOverwriteStrm: false,
    downloadMeta: true,
    metaSource: 'drive_api',
    metaExts: '.nfo,.jpg',
    conflictPolicy: 'local_upload',
    uploadWhitelist: '.nfo',
    concurrency: 4,
    notifyEmby: true,
    notifyRclone: false,
    showAdvanced: false,
    running: false,
    result: null,
    ...overrides,
  };
}

describe('SyncCloudTargetSection', () => {
  it('invokes task selection, input, and notification callbacks', async () => {
    const user = userEvent.setup();
    const onTaskSelect = vi.fn();
    const setField = vi.fn();
    const task = makeTask({
      id: 'task-1',
      drive_id: 'drv-1',
      name: 'Movies Sync',
      strm_output_dir: '/data/strm/Movies',
    });

    render(
      <SyncCloudTargetSection
        driveTasks={[task]}
        state={makeSyncState()}
        onTaskSelect={onTaskSelect}
        setField={setField}
      />
    );

    await user.selectOptions(screen.getByLabelText('关联同步任务'), 'task-1');
    expect(onTaskSelect).toHaveBeenCalledWith('task-1');

    await user.type(screen.getByPlaceholderText('/Media/cloud/my-drive'), '/mnt/gd');
    expect(setField).toHaveBeenCalledWith('localMountRoot', '/');

    await user.click(screen.getByLabelText('同步后刷 Emby'));
    expect(setField).toHaveBeenCalledWith('notifyEmby', false);

    await user.click(screen.getByLabelText('同步后刷 Rclone'));
    expect(setField).toHaveBeenCalledWith('notifyRclone', true);
  });
});

describe('SyncCloudMetaSection', () => {
  it('updates downloadMeta, concurrency, metaExts, and uploadWhitelist fields', async () => {
    const user = userEvent.setup();
    const setField = vi.fn();

    render(<SyncCloudMetaSection state={makeSyncState()} setField={setField} />);

    await user.click(screen.getByLabelText('启用元数据同步'));
    expect(setField).toHaveBeenCalledWith('downloadMeta', false);

    await user.type(screen.getByLabelText('元数据 API 并发数'), '8');
    expect(setField).toHaveBeenCalledWith('concurrency', 48);

    await user.type(screen.getByLabelText('元数据扩展名'), ',.srt');
    expect(setField).toHaveBeenCalledWith('metaExts', '.nfo,.jpg,');

    await user.type(screen.getByLabelText('允许回传云端白名单'), ',.png');
    expect(setField).toHaveBeenCalledWith('uploadWhitelist', '.nfo,');
  });
});
