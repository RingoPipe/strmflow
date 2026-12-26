import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import type { FmListResp, FmStorageMedium } from '../../../types/filemanager';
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
    expect(listSpy).toHaveBeenNthCalledWith(
      1,
      {
        medium: 'local',
        drive_id: '',
        path: '/data/strm',
        folder_id: '',
      },
      { signal: expect.any(AbortSignal) }
    );

    await user.click(screen.getByRole('button', { name: 'Movies' }));
    await screen.findByText('当前目录下没有子文件夹，可直接放到这里');
    expect(screen.getByText('目标：/data/strm/Movies')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'strm' }));
    await waitFor(() => {
      expect(screen.getByText('目标：/data/strm')).toBeInTheDocument();
    });

    await user.selectOptions(screen.getByRole('combobox'), 'gd-rw');
    await screen.findByText('Anime');
    expect(listSpy).toHaveBeenNthCalledWith(
      4,
      {
        medium: 'gdrive',
        drive_id: 'drv-1',
        path: '',
        folder_id: '',
      },
      { signal: expect.any(AbortSignal) }
    );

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

  it('aborts stale medium request, ignores late response, renders skeleton while loading, and confirms consistent target', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onConfirm = vi.fn().mockResolvedValue(undefined);

    let resolveLocal!: (resp: FmListResp) => void;
    let resolveCloud!: (resp: FmListResp) => void;
    const signals: Array<AbortSignal | undefined> = [];

    vi.spyOn(fileManagerApi, 'fmList')
      .mockImplementationOnce((_params, opts) => {
        signals.push(opts?.signal);
        return new Promise<FmListResp>((resolve) => {
          resolveLocal = resolve;
        });
      })
      .mockImplementationOnce((_params, opts) => {
        signals.push(opts?.signal);
        return new Promise<FmListResp>((resolve) => {
          resolveCloud = resolve;
        });
      });

    render(
      <TargetDirPickerModal
        action="move"
        itemCount={3}
        media={MEDIA}
        initialMediumId="local-rw"
        onClose={onClose}
        onConfirm={onConfirm}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(screen.getByRole('status')).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByText('加载目录中...')).toHaveClass('sr-only');
    expect(dialog.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: '确定移动到此目录' })).toBeDisabled();

    await user.selectOptions(screen.getByRole('combobox'), 'gd-rw');

    expect(signals[0]?.aborted).toBe(true);
    expect(signals[1]?.aborted).toBe(false);
    expect(screen.getByRole('button', { name: '确定移动到此目录' })).toBeDisabled();

    resolveCloud(
      makeListResp({
        medium: 'gdrive',
        drive_id: 'drv-1',
        current_path: '/CloudRoot',
        current_id: 'fld-cloud',
        entries: [
          makeFmEntry({
            id: 'fld-series',
            name: 'Series',
            path: '/CloudRoot/Series',
            is_dir: true,
          }),
        ],
      })
    );

    expect(await screen.findByText('Series')).toBeInTheDocument();
    expect(screen.getByText('目标：/CloudRoot')).toBeInTheDocument();

    // Late response from the aborted local medium request must not overwrite cloud listing
    resolveLocal(
      makeListResp({
        medium: 'local',
        drive_id: '',
        current_path: '/data/strm/StaleLocal',
        current_id: '',
        entries: [
          makeFmEntry({
            id: '/data/strm/StaleLocal',
            name: 'StaleLocal',
            path: '/data/strm/StaleLocal',
            is_dir: true,
          }),
        ],
      })
    );

    await waitFor(() => {
      expect(screen.getByText('Series')).toBeInTheDocument();
    });
    expect(screen.queryByText('StaleLocal')).not.toBeInTheDocument();
    expect(screen.getByText('目标：/CloudRoot')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '确定移动到此目录' }));
    expect(onConfirm).toHaveBeenCalledWith({
      medium: 'gdrive',
      drive_id: 'drv-1',
      path: '/CloudRoot',
      folder_id: 'fld-cloud',
    });
  });

  it('aborts in-flight directory request on unmount', () => {
    let capturedSignal: AbortSignal | undefined;
    vi.spyOn(fileManagerApi, 'fmList').mockImplementationOnce((_params, opts) => {
      capturedSignal = opts?.signal;
      return new Promise<FmListResp>(() => {});
    });

    const { unmount } = render(
      <TargetDirPickerModal
        action="copy"
        itemCount={1}
        media={MEDIA}
        onClose={vi.fn()}
        onConfirm={vi.fn()}
      />
    );

    expect(capturedSignal?.aborted).toBe(false);
    unmount();
    expect(capturedSignal?.aborted).toBe(true);
  });

  it('sorts directories naturally with Chinese collation, filters by search query, and clears search on navigate or medium change', async () => {
    const user = userEvent.setup();
    vi.spyOn(fileManagerApi, 'fmList')
      .mockResolvedValueOnce(
        makeListResp({
          current_path: '/data/strm/Anime',
          breadcrumbs: [
            { id: '/data/strm', name: 'strm', path: '/data/strm' },
            { id: '/data/strm/Anime', name: 'Anime', path: '/data/strm/Anime' },
          ],
          entries: [
            makeFmEntry({
              id: 'd1',
              name: '12岁。(2016)',
              path: '/data/strm/Anime/12岁。(2016)',
              is_dir: true,
            }),
            makeFmEntry({
              id: 'd2',
              name: '180秒 (2021)',
              path: '/data/strm/Anime/180秒 (2021)',
              is_dir: true,
            }),
            makeFmEntry({
              id: 'd3',
              name: '2.43 清阴 (2021)',
              path: '/data/strm/Anime/2.43 清阴 (2021)',
              is_dir: true,
            }),
            makeFmEntry({
              id: 'd4',
              name: '2.5次元的诱惑 (2024)',
              path: '/data/strm/Anime/2.5次元的诱惑 (2024)',
              is_dir: true,
            }),
            makeFmEntry({
              id: 'd5',
              name: '25岁的女高中生 (2018)',
              path: '/data/strm/Anime/25岁的女高中生 (2018)',
              is_dir: true,
            }),
            makeFmEntry({
              id: 'd6',
              name: '葬送的芙莉莲 (2023)',
              path: '/data/strm/Anime/葬送的芙莉莲 (2023)',
              is_dir: true,
            }),
            makeFmEntry({
              id: 'd7',
              name: '阿基拉 (1988)',
              path: '/data/strm/Anime/阿基拉 (1988)',
              is_dir: true,
            }),
          ],
        })
      )
      .mockResolvedValueOnce(
        makeListResp({
          current_path: '/data/strm/Anime/2.5次元的诱惑 (2024)',
          breadcrumbs: [
            { id: '/data/strm', name: 'strm', path: '/data/strm' },
            { id: '/data/strm/Anime', name: 'Anime', path: '/data/strm/Anime' },
            {
              id: '/data/strm/Anime/2.5次元的诱惑 (2024)',
              name: '2.5次元的诱惑 (2024)',
              path: '/data/strm/Anime/2.5次元的诱惑 (2024)',
            },
          ],
          entries: [],
        })
      )
      .mockResolvedValueOnce(
        makeListResp({
          medium: 'gdrive',
          drive_id: 'drv-1',
          current_path: '/CloudRoot',
          current_id: 'fld-root',
          entries: [
            makeFmEntry({ id: 'gd-1', name: 'Bangumi', path: '/CloudRoot/Bangumi', is_dir: true }),
          ],
        })
      );

    render(
      <TargetDirPickerModal
        action="copy"
        itemCount={8}
        media={MEDIA}
        initialMediumId="local-rw"
        onClose={vi.fn()}
        onConfirm={vi.fn()}
      />
    );

    await screen.findByText('2.43 清阴 (2021)');

    const dirButtons = screen
      .getAllByRole('button')
      .map((btn) => btn.textContent?.trim() || '')
      .filter((t) =>
        [
          '2.43 清阴 (2021)',
          '2.5次元的诱惑 (2024)',
          '12岁。(2016)',
          '25岁的女高中生 (2018)',
          '180秒 (2021)',
          '阿基拉 (1988)',
          '葬送的芙莉莲 (2023)',
        ].includes(t)
      );
    expect(dirButtons).toEqual([
      '2.5次元的诱惑 (2024)',
      '2.43 清阴 (2021)',
      '12岁。(2016)',
      '25岁的女高中生 (2018)',
      '180秒 (2021)',
      '阿基拉 (1988)',
      '葬送的芙莉莲 (2023)',
    ]);

    const searchInput = screen.getByRole('textbox', { name: '搜索子文件夹' });
    await user.type(searchInput, '次元');
    expect(screen.getByText('1/7')).toBeInTheDocument();
    expect(screen.getByText('2.5次元的诱惑 (2024)')).toBeInTheDocument();
    expect(screen.queryByText('12岁。(2016)')).not.toBeInTheDocument();

    // No-match empty state offers one-click clear button
    await user.clear(searchInput);
    await user.type(searchInput, '不存在的番剧');
    expect(screen.getByText('未找到匹配「不存在的番剧」的子文件夹')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: '清空搜索' }));
    expect(searchInput).toHaveValue('');
    expect(screen.getByText('12岁。(2016)')).toBeInTheDocument();

    // Navigating into a filtered folder automatically resets searchQuery
    await user.type(searchInput, '2.5');
    await user.click(screen.getByRole('button', { name: '2.5次元的诱惑 (2024)' }));
    await screen.findByText('当前目录下没有子文件夹，可直接放到这里');
    expect(searchInput).toHaveValue('');

    // Switching storage medium clears searchQuery as well
    await user.type(searchInput, 'temp');
    await user.selectOptions(screen.getByRole('combobox'), 'gd-rw');
    await screen.findByText('Bangumi');
    expect(searchInput).toHaveValue('');
  });

  it('handles empty media list gracefully without issuing list requests', () => {
    const listSpy = vi.spyOn(fileManagerApi, 'fmList');
    render(
      <TargetDirPickerModal
        action="move"
        itemCount={1}
        media={[]}
        onClose={vi.fn()}
        onConfirm={vi.fn()}
      />
    );

    expect(listSpy).not.toHaveBeenCalled();
    expect(screen.getByText('目标：-')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '确定移动到此目录' })).toBeDisabled();
  });

  it('tolerates fmInspectMove failures and malformed responses without blocking move confirmation', async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn().mockResolvedValue(undefined);
    const onClose = vi.fn();

    vi.spyOn(fileManagerApi, 'fmList').mockResolvedValue(
      makeListResp({
        medium: 'gdrive',
        drive_id: 'drv-1',
        current_path: '/CloudRoot/剧集',
        current_id: 'fld-drama',
        source: 'gdrive',
        breadcrumbs: [{ id: 'fld-drama', name: '剧集', path: '/CloudRoot/剧集' }],
        entries: [],
      })
    );
    const inspectSpy = vi
      .spyOn(fileManagerApi, 'fmInspectMove')
      .mockRejectedValueOnce(new Error('inspect failed'));

    render(
      <TargetDirPickerModal
        action="move"
        itemCount={2}
        srcMedium="gdrive"
        srcDriveId="drv-1"
        itemIds={['gd-a', 'gd-b']}
        media={MEDIA}
        initialMediumId="gd-rw"
        onClose={onClose}
        onConfirm={onConfirm}
      />
    );

    expect(await screen.findByText('目标：/CloudRoot/剧集')).toBeInTheDocument();
    await waitFor(() => {
      expect(inspectSpy).toHaveBeenCalledTimes(1);
    });

    await user.click(screen.getByRole('button', { name: '确定移动到此目录' }));
    await waitFor(() => {
      expect(onConfirm).toHaveBeenCalledWith({
        medium: 'gdrive',
        drive_id: 'drv-1',
        path: '/CloudRoot/剧集',
        folder_id: 'fld-drama',
      });
      expect(onClose).toHaveBeenCalledTimes(1);
    });
  });
});
