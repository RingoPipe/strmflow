import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import type { FmListResp, FmStorageMedium } from '../../../types';
import { TargetDirPickerModal } from './TargetDirPickerModal';

const MEDIA: FmStorageMedium[] = [
  makeMedium({
    id: 'local-ro',
    medium: 'local',
    drive_id: '',
    label: '只读目录',
    subtitle: '/mnt/ro',
    root_path: '/mnt/ro',
    read_only: true,
  }),
  makeMedium({
    id: 'local-rw',
    medium: 'local',
    drive_id: '',
    label: '本地 STRM',
    subtitle: '/data/strm',
    root_path: '/data/strm',
    read_only: false,
  }),
  makeMedium({
    id: 'gd-rw',
    medium: 'gdrive',
    drive_id: 'drv-1',
    label: '主网盘',
    subtitle: 'Team Drive',
    root_path: '/',
    read_only: false,
  }),
];

function makeListResp(overrides: Partial<FmListResp> = {}): FmListResp {
  return {
    medium: 'local',
    drive_id: '',
    current_path: '/data/strm',
    current_id: '',
    source: 'local',
    read_only: false,
    account_name: '',
    breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
    entries: [],
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('TargetDirPickerModal', () => {
  it('loads writable medium, navigates folders and breadcrumbs, switches media, and confirms copy', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();

    let resolveConfirm!: () => void;
    const onConfirm = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveConfirm = resolve;
        })
    );

    const listSpy = vi
      .spyOn(fileManagerApi, 'fmList')
      .mockResolvedValueOnce(
        makeListResp({
          current_path: '/data/strm',
          breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
          entries: [
            makeFmEntry({
              id: '/data/strm/Movies',
              name: 'Movies',
              path: '/data/strm/Movies',
              is_dir: true,
              size: 0,
              ext: '',
            }),
            makeFmEntry({
              id: '/data/strm/readme.txt',
              name: 'readme.txt',
              path: '/data/strm/readme.txt',
              is_dir: false,
              size: 100,
              ext: '.txt',
            }),
          ],
        })
      )
      .mockResolvedValueOnce(
        makeListResp({
          current_path: '/data/strm/Movies',
          breadcrumbs: [
            { id: '/data/strm', name: 'strm', path: '/data/strm' },
            { id: '/data/strm/Movies', name: 'Movies', path: '/data/strm/Movies' },
          ],
          entries: [],
        })
      )
      .mockResolvedValueOnce(
        makeListResp({
          current_path: '/data/strm',
          breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
          entries: [],
        })
      )
      .mockResolvedValueOnce(
        makeListResp({
          medium: 'gdrive',
          drive_id: 'drv-1',
          current_path: '/CloudRoot',
          current_id: 'fld-root',
          source: 'gdrive',
          breadcrumbs: [{ id: 'fld-root', name: '主网盘', path: '/CloudRoot' }],
          entries: [
            makeFmEntry({
              id: 'fld-sub',
              name: 'Anime',
              path: '/CloudRoot/Anime',
              is_dir: true,
              size: 0,
              ext: '',
            }),
          ],
        })
      );

    render(
      <TargetDirPickerModal
        action="copy"
        itemCount={2}
        media={MEDIA}
        onClose={onClose}
        onConfirm={onConfirm}
      />
    );

    expect(screen.getByText('复制 2 个项目到目标位置')).toBeInTheDocument();
    await screen.findByText('Movies');
    expect(screen.queryByText('readme.txt')).not.toBeInTheDocument();
    expect(listSpy).toHaveBeenNthCalledWith(1, {
      medium: 'local',
      drive_id: '',
      path: '/data/strm',
      folder_id: '',
    });

    await user.click(screen.getByRole('button', { name: 'Movies' }));
    await screen.findByText('当前目录下没有子文件夹，可直接放到这里');
    expect(screen.getByText('目标：/data/strm/Movies')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'strm' }));
    await waitFor(() => {
      expect(screen.getByText('目标：/data/strm')).toBeInTheDocument();
    });

    await user.selectOptions(screen.getByRole('combobox'), 'gd-rw');
    await screen.findByText('Anime');
    expect(listSpy).toHaveBeenNthCalledWith(4, {
      medium: 'gdrive',
      drive_id: 'drv-1',
      path: '',
      folder_id: '',
    });

    const confirmBtn = screen.getByRole('button', { name: '确定复制到此目录' });
    await user.click(confirmBtn);
    expect(confirmBtn).toBeDisabled();
    expect(onConfirm).toHaveBeenCalledWith({
      medium: 'gdrive',
      drive_id: 'drv-1',
      path: '/CloudRoot',
      folder_id: 'fld-root',
    });

    resolveConfirm();
    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });

  it('shows move labels, surfaces listing errors, and handles cancel', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onConfirm = vi.fn();

    vi.spyOn(fileManagerApi, 'fmList').mockRejectedValueOnce(new Error('目录不可达'));

    render(
      <TargetDirPickerModal
        action="move"
        itemCount={1}
        media={MEDIA}
        initialMediumId="local-rw"
        onClose={onClose}
        onConfirm={onConfirm}
      />
    );

    expect(screen.getByText('移动 1 个项目到目标位置')).toBeInTheDocument();
    await screen.findByText('目录不可达');
    expect(screen.getByRole('button', { name: '确定移动到此目录' })).toBeDisabled();

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onConfirm).not.toHaveBeenCalled();
  });
});
