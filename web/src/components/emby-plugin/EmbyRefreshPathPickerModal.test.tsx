import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../api/filemanager';
import { integrationsApi } from '../../api/integrations';
import { makeFmEntry, makeMedium } from '../../test/fixtures';
import type { FmListResp, FmStorageMedium } from '../../types/filemanager';
import { EmbyRefreshPathPickerModal } from './EmbyRefreshPathPickerModal';

const MEDIA: FmStorageMedium[] = [
  makeMedium({
    id: 'local-strm',
    medium: 'local',
    drive_id: '',
    label: 'STRM 输出',
    subtitle: '/E',
    root_path: '/E',
    read_only: false,
  }),
  makeMedium({
    id: 'gd-anime',
    medium: 'gdrive',
    drive_id: 'drv-1',
    label: 'gdshare',
    subtitle: 'Team Drive',
    root_path: '/',
    read_only: true,
  }),
];

function makeListResp(overrides: Partial<FmListResp> = {}): FmListResp {
  return {
    medium: 'local',
    drive_id: '',
    current_path: '/E',
    current_id: '',
    source: 'local',
    read_only: false,
    account_name: '',
    breadcrumbs: [{ id: '/E', name: 'E', path: '/E' }],
    entries: [],
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('EmbyRefreshPathPickerModal', () => {
  it('loads media, sorts and filters folders, inspects cloud metadata for browsed dir, and confirms selection', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onSelectPath = vi.fn();

    vi.spyOn(fileManagerApi, 'fmListMedia').mockResolvedValueOnce(MEDIA);
    vi.spyOn(fileManagerApi, 'fmList')
      .mockResolvedValueOnce(
        makeListResp({
          current_path: '/E/Anime',
          breadcrumbs: [
            { id: '/E', name: 'E', path: '/E' },
            { id: '/E/Anime', name: 'Anime', path: '/E/Anime' },
          ],
          entries: [
            makeFmEntry({ id: 'd1', name: '12岁', path: '/E/Anime/12岁', is_dir: true }),
            makeFmEntry({ id: 'd2', name: '2.5次元', path: '/E/Anime/2.5次元', is_dir: true }),
          ],
        })
      )
      .mockResolvedValueOnce(
        makeListResp({
          medium: 'gdrive',
          drive_id: 'drv-1',
          current_path: '/gdshare/Anime',
          current_id: 'fld-root',
          breadcrumbs: [{ id: 'fld-root', name: 'gdshare', path: '/gdshare/Anime' }],
          entries: [
            makeFmEntry({
              id: 'fld-show',
              name: 'ShowA',
              path: '/gdshare/Anime/ShowA',
              is_dir: true,
            }),
          ],
        })
      )
      .mockResolvedValueOnce(
        makeListResp({
          medium: 'gdrive',
          drive_id: 'drv-1',
          current_path: '/gdshare/Anime/ShowA',
          current_id: 'fld-show',
          breadcrumbs: [
            { id: 'fld-root', name: 'gdshare', path: '/gdshare/Anime' },
            { id: 'fld-show', name: 'ShowA', path: '/gdshare/Anime/ShowA' },
          ],
          entries: [],
        })
      );

    const inspectSpy = vi.spyOn(integrationsApi, 'inspectEmbyForceRefresh').mockResolvedValue({
      resolved_path: '/E/Anime/ShowA',
      matched_task: {
        task_id: 'task-1',
        task_name: 'Anime',
        drive_id: 'drv-1',
        drive_name: 'gdshare',
        cloud_dir_path: '/gdshare/Anime/ShowA',
        local_dir_path: '/E/Anime/ShowA',
        conflict_policy: 'KeepLocal',
        download_missing_meta: true,
      },
      cloud_meta_count: 5,
      missing_local_count: 3,
      diff_local_count: 1,
      synced_identical_count: 1,
      oversized_count: 0,
      sample_missing_names: ['banner.jpg'],
      sample_diff_names: ['poster.jpg'],
      can_pull_cloud_meta: true,
    });

    render(<EmbyRefreshPathPickerModal onClose={onClose} onSelectPath={onSelectPath} />);

    await screen.findByText('2.5次元');
    const searchInput = screen.getByRole('textbox', { name: '搜索子文件夹' });
    await user.type(searchInput, '2.5');
    expect(screen.getByText('2.5次元')).toBeInTheDocument();
    expect(screen.queryByText('12岁')).not.toBeInTheDocument();

    // Switch to read-only cloud drive (must remain selectable for Emby refresh path picking)
    await user.selectOptions(screen.getByRole('combobox'), 'gd-anime');
    await screen.findByText('ShowA');
    expect(searchInput).toHaveValue('');

    await user.click(screen.getByRole('button', { name: 'ShowA' }));
    await screen.findByText('当前目录下没有子文件夹，可直接放到这里');

    await waitFor(() => {
      expect(inspectSpy).toHaveBeenCalledWith('/gdshare/Anime/ShowA', {
        signal: expect.any(AbortSignal),
      });
    });
    expect(await screen.findByText(/关联任务「Anime」/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '选定此目录' }));
    expect(onSelectPath).toHaveBeenCalledWith('/gdshare/Anime/ShowA');
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('surfaces media load failure cleanly', async () => {
    vi.spyOn(fileManagerApi, 'fmListMedia').mockRejectedValueOnce(new Error('介质加载失败'));
    render(<EmbyRefreshPathPickerModal onClose={vi.fn()} onSelectPath={vi.fn()} />);
    expect(await screen.findByText('介质加载失败')).toBeInTheDocument();
  });
});
