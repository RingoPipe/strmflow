import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import type { SyncCloudState } from '../useSyncCloudModal';
import { SyncCloudAdvancedFields } from './SyncCloudAdvancedFields';
import { SyncCloudResultPanel } from './SyncCloudResultPanel';

function makeSyncState(overrides: Partial<SyncCloudState> = {}): SyncCloudState {
  return {
    preset: 'standard',
    taskId: '',
    outputDir: '/Media/strm',
    localMountRoot: '',
    strmMode: 'cloud',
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
    conflictPolicy: 'cloud_overwrite',
    uploadWhitelist: '.nfo',
    concurrency: 4,
    notifyEmby: true,
    notifyRclone: false,
    showAdvanced: true,
    running: false,
    result: null,
    ...overrides,
  };
}

describe('SyncCloudAdvancedFields', () => {
  it('wires cloud link, filter, and checkbox field callbacks', async () => {
    const user = userEvent.setup();
    const setField = vi.fn();

    render(<SyncCloudAdvancedFields state={makeSyncState()} setField={setField} />);

    await user.selectOptions(screen.getByLabelText('STRM 模式'), 'local');
    expect(setField).toHaveBeenCalledWith('strmMode', 'local');

    await user.selectOptions(screen.getByLabelText('直链格式'), 'alist');
    expect(setField).toHaveBeenCalledWith('cloudLinkType', 'alist');

    await user.type(screen.getByLabelText('直链基础 URL'), 'h');
    expect(setField).toHaveBeenCalledWith('cloudBaseUrl', 'h');

    await user.type(screen.getByLabelText('URL 后缀参数'), '?');
    expect(setField).toHaveBeenCalledWith('cloudUrlSuffix', '?');

    await user.type(screen.getByLabelText('最小视频体积 (MB)'), '0');
    expect(setField).toHaveBeenCalledWith('minVideoSizeMb', 50);

    await user.type(screen.getByLabelText('路径剥离前缀'), '/');
    expect(setField).toHaveBeenCalledWith('strmStripPrefix', '/');

    await user.type(screen.getByLabelText('视频扩展名'), ',');
    expect(setField).toHaveBeenCalledWith('strmExts', '.mkv,.mp4,');

    await user.type(screen.getByLabelText('排除关键词（逗号分隔）'), 'a');
    expect(setField).toHaveBeenCalledWith('excludeKeywords', 'a');

    await user.click(screen.getByLabelText('强制覆盖已存在的同名 STRM'));
    expect(setField).toHaveBeenCalledWith('forceOverwriteStrm', true);

    await user.click(screen.getByLabelText('跳过 BDMV / DVD 碎片文件'));
    expect(setField).toHaveBeenCalledWith('skipBdmv', false);
  });
});

describe('SyncCloudResultPanel', () => {
  it('renders single-line and multi-line messages and omits log list when empty', () => {
    const { rerender } = render(
      <SyncCloudResultPanel
        result={{
          dry_run: true,
          output_dir: '/data/strm',
          succeeded: 2,
          failed: 0,
          strm_created: 1,
          strm_updated: 1,
          meta_downloaded: 2,
          meta_uploaded: 0,
          skipped: 1,
          messages: ['[STRM] Single.strm', '[STRM] Dual.strm\n-> https://example.com/Dual.mkv'],
          errors: [],
        }}
      />
    );

    expect(screen.getByRole('status')).toHaveTextContent('预演结果（未写入磁盘）');
    expect(screen.getByText('[STRM] Single.strm')).toBeInTheDocument();
    expect(screen.getByText('[STRM] Dual.strm')).toBeInTheDocument();
    expect(screen.getByText('-> https://example.com/Dual.mkv')).toBeInTheDocument();

    rerender(
      <SyncCloudResultPanel
        result={{
          dry_run: false,
          output_dir: '/data/strm',
          succeeded: 1,
          failed: 0,
          strm_created: 1,
          strm_updated: 0,
          meta_downloaded: 0,
          meta_uploaded: 1,
          skipped: 0,
          messages: [],
          errors: [],
        }}
      />
    );

    expect(screen.getByRole('status')).toHaveTextContent('同步执行完成');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});
