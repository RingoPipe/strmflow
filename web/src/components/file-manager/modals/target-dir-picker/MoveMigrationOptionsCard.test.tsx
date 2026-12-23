import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../../api/filemanager';
import { makeFmEntry, makeMedium } from '../../../../test/fixtures';
import type { FmListResp, FmMoveInspectResp, FmStorageMedium } from '../../../../types/filemanager';
import { formatBatchOpFeedback } from '../../hooks/filePaneActionHelpers';
import { TargetDirPickerModal } from '../TargetDirPickerModal';

const MEDIA: FmStorageMedium[] = [
  makeMedium({
    id: 'local-rw',
    medium: 'local',
    drive_id: '',
    label: '本地 STRM',
    subtitle: '/Media/Anime',
    root_path: '/Media/Anime',
    read_only: false,
  }),
  makeMedium({
    id: 'gd-src',
    medium: 'gdrive',
    drive_id: 'drv-air',
    label: '追新盘',
    subtitle: 'AiringDrive',
    root_path: '/',
    read_only: false,
  }),
  makeMedium({
    id: 'gd-dst',
    medium: 'gdrive',
    drive_id: 'drv-arc',
    label: '完结盘',
    subtitle: 'ArchiveDrive',
    root_path: '/',
    read_only: false,
  }),
];

function makeGdriveList(driveId: string, path: string, folderId: string): FmListResp {
  return {
    medium: 'gdrive',
    drive_id: driveId,
    current_path: path,
    current_id: folderId,
    source: 'gdrive',
    read_only: false,
    account_name: 'acc',
    breadcrumbs: [{ id: folderId, name: path, path }],
    entries: [
      makeFmEntry({
        id: 'sub-1',
        name: 'Done',
        path: `${path}/Done`,
        is_dir: true,
        size: 0,
        ext: '',
      }),
    ],
  };
}

function makeInspectResp(overrides: Partial<FmMoveInspectResp> = {}): FmMoveInspectResp {
  return {
    same_drive: false,
    src_task: {
      task_id: 'task-air',
      task_name: '追新动漫',
      drive_id: 'drv-air',
      strm_root: '/Media/Airing',
      mapping_cloud_path: '/AiringDrive/Anime',
      local_target_path: '/Media/Airing/ShowA',
    },
    dst_task: {
      task_id: 'task-arc',
      task_name: '完结动漫',
      drive_id: 'drv-arc',
      strm_root: '/Media/Archive',
      mapping_cloud_path: '/ArchiveDrive/Done',
      local_target_path: '/Media/Archive',
    },
    src_local_path: '/Media/Airing/ShowA',
    dst_local_path: '/Media/Archive',
    local_strm_count: 12,
    local_meta_count: 8,
    target_conflict_count: 1,
    default_enabled: true,
    suggested_strm_mode: 'regenerate_by_task',
    reason: '已识别源/目标同步任务（跨盘）',
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('TargetDirPickerModal move migration options', () => {
  it('inspects cross-drive dual-task move, defaults enabled, and submits migration options', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onConfirm = vi.fn().mockResolvedValue(undefined);

    vi.spyOn(fileManagerApi, 'fmList').mockResolvedValue(
      makeGdriveList('drv-arc', '/ArchiveDrive/Done', 'fld-done')
    );
    const inspectSpy = vi
      .spyOn(fileManagerApi, 'fmInspectMove')
      .mockResolvedValue(makeInspectResp());

    render(
      <TargetDirPickerModal
        action="move"
        itemCount={1}
        srcMedium="gdrive"
        srcDriveId="drv-air"
        itemIds={['f-show']}
        media={MEDIA}
        initialMediumId="gd-dst"
        onClose={onClose}
        onConfirm={onConfirm}
      />
    );

    await waitFor(() => expect(inspectSpy).toHaveBeenCalledTimes(1));
    expect(await screen.findByText('追新动漫')).toBeInTheDocument();
    expect(screen.getByText('完结动漫')).toBeInTheDocument();
    expect(screen.getByText('跨盘移动')).toBeInTheDocument();
    expect(screen.getByText(/目标同名 1 个/)).toBeInTheDocument();

    await user.selectOptions(screen.getByLabelText('同名元数据冲突策略'), 'keep_newer');
    await user.click(screen.getByRole('switch', { name: '联动刷新 Rclone' }));

    await user.click(screen.getByRole('button', { name: '确定移动到此目录' }));

    await waitFor(() => expect(onConfirm).toHaveBeenCalledTimes(1));
    expect(onConfirm).toHaveBeenCalledWith({
      medium: 'gdrive',
      drive_id: 'drv-arc',
      path: '/ArchiveDrive/Done',
      folder_id: 'fld-done',
      migration: {
        enabled: true,
        conflict_policy: 'keep_newer',
        strm_mode: 'regenerate_by_task',
        custom_src_local_dir: undefined,
        custom_dst_local_dir: undefined,
        strm_rewrite_from_prefix: undefined,
        strm_rewrite_to_prefix: undefined,
        refresh_emby: true,
        refresh_rclone: false,
      },
    });
  });

  it('supports non-task custom local paths and STRM prefix rewriting when toggled on', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onConfirm = vi.fn().mockResolvedValue(undefined);

    vi.spyOn(fileManagerApi, 'fmList').mockResolvedValue(
      makeGdriveList('drv-air', '/AiringDrive/Other', 'fld-other')
    );
    vi.spyOn(fileManagerApi, 'fmInspectMove').mockResolvedValue(
      makeInspectResp({
        same_drive: true,
        src_task: null,
        dst_task: null,
        default_enabled: false,
        suggested_strm_mode: 'meta_only',
        target_conflict_count: 0,
        reason: '源与目标均未命中同步任务',
      })
    );

    render(
      <TargetDirPickerModal
        action="move"
        itemCount={2}
        srcMedium="gdrive"
        srcDriveId="drv-air"
        itemIds={['f-1', 'f-2']}
        media={MEDIA}
        initialMediumId="gd-src"
        onClose={onClose}
        onConfirm={onConfirm}
      />
    );

    expect(await screen.findByText('源与目标均未命中同步任务')).toBeInTheDocument();
    expect(screen.getByText('同盘移动')).toBeInTheDocument();

    await user.click(screen.getByRole('switch', { name: '联动迁移本地元数据与 STRM' }));
    await user.type(screen.getByLabelText('自定义本地源父目录'), '/Media/Src');
    await user.type(screen.getByLabelText('自定义本地目标目录'), '/Media/Dst');
    await user.selectOptions(screen.getByLabelText('非任务目录 STRM 处理'), 'rewrite_prefix');
    await user.type(screen.getByLabelText('STRM 原路径前缀'), '/Airing');
    await user.type(screen.getByLabelText('STRM 新路径前缀'), '/Archive');
    await user.click(screen.getByRole('switch', { name: '联动刷新 Emby' }));

    await user.click(screen.getByRole('button', { name: '确定移动到此目录' }));

    await waitFor(() => expect(onConfirm).toHaveBeenCalledTimes(1));
    expect(onConfirm).toHaveBeenCalledWith(
      expect.objectContaining({
        migration: expect.objectContaining({
          enabled: true,
          strm_mode: 'rewrite_prefix',
          custom_src_local_dir: '/Media/Src',
          custom_dst_local_dir: '/Media/Dst',
          strm_rewrite_from_prefix: '/Airing',
          strm_rewrite_to_prefix: '/Archive',
          refresh_emby: false,
          refresh_rclone: true,
        }),
      })
    );
  });

  it('handles inspect API error gracefully and omits migration when disabled', async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn().mockResolvedValue(undefined);

    vi.spyOn(fileManagerApi, 'fmList').mockResolvedValue(
      makeGdriveList('drv-arc', '/ArchiveDrive/Done', 'fld-done')
    );
    vi.spyOn(fileManagerApi, 'fmInspectMove').mockRejectedValue(new Error('network error'));

    render(
      <TargetDirPickerModal
        action="move"
        itemCount={1}
        srcMedium="gdrive"
        srcDriveId="drv-air"
        itemIds={['f-show']}
        media={MEDIA}
        initialMediumId="gd-dst"
        onClose={vi.fn()}
        onConfirm={onConfirm}
      />
    );

    await waitFor(() =>
      expect(screen.getByRole('button', { name: '确定移动到此目录' })).toBeEnabled()
    );
    await user.click(screen.getByRole('button', { name: '确定移动到此目录' }));

    await waitFor(() => expect(onConfirm).toHaveBeenCalledTimes(1));
    expect(onConfirm).toHaveBeenCalledWith({
      medium: 'gdrive',
      drive_id: 'drv-arc',
      path: '/ArchiveDrive/Done',
      folder_id: 'fld-done',
    });
  });

  it('formats batch feedback with migration summary counts', () => {
    const fb = formatBatchOpFeedback('移动', '移动', {
      succeeded: 2,
      failed: 0,
      errors: [],
      migration_summary: {
        enabled: true,
        moved_meta_files: 6,
        regenerated_strms: 10,
        rewritten_strms: 2,
        skipped_conflicts: 0,
        stashed_items: 0,
        reclaimed_items: 0,
        emby_notified: true,
        messages: [],
        warnings: [],
      },
    });
    expect(fb).toEqual({
      type: 'success',
      text: '已移动 2 个项目（联动搬移元数据 6 个，更新 STRM 12 个）',
    });
  });
});
