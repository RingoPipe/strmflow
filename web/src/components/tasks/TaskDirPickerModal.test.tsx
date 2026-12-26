import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { drivesApi } from '../../api/drives';
import type { CloudNode } from '../../types/drives';
import { TaskDirPickerModal } from './TaskDirPickerModal';
import { getToasts } from '../../stores/toastStore';

function makeNode(overrides: Partial<CloudNode> & Pick<CloudNode, 'id' | 'name'>): CloudNode {
  return {
    drive_id: 'drv-1',
    parent_id: 'drv-1',
    is_dir: true,
    size: 0,
    mime_type: 'application/vnd.google-apps.folder',
    md5_checksum: '',
    modified_time: 0,
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('TaskDirPickerModal', () => {
  it('browses folders, toggles selection across levels, confirms picked mappings, and closes', async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn();
    const onClose = vi.fn();

    const browseSpy = vi
      .spyOn(drivesApi, 'browseTree')
      .mockResolvedValueOnce({
        parent_id: 'drv-1',
        current_path: '/',
        items: [
          makeNode({ id: 'dir-movies', name: 'Movies', is_dir: true }),
          makeNode({ id: 'dir-tv', name: 'TV', is_dir: true }),
          makeNode({
            id: 'file-1',
            name: 'readme.txt',
            is_dir: false,
            size: 128,
            mime_type: 'text/plain',
          }),
        ],
      })
      .mockResolvedValueOnce({
        parent_id: 'dir-tv',
        current_path: '/TV',
        items: [makeNode({ id: 'dir-anime', name: 'Anime', parent_id: 'dir-tv', is_dir: true })],
      })
      .mockResolvedValueOnce({
        parent_id: 'drv-1',
        current_path: '/',
        items: [
          makeNode({ id: 'dir-movies', name: 'Movies', is_dir: true }),
          makeNode({ id: 'dir-tv', name: 'TV', is_dir: true }),
        ],
      });

    render(
      <TaskDirPickerModal
        driveId="drv-1"
        driveName="My Drive"
        onConfirm={onConfirm}
        onClose={onClose}
      />
    );

    await screen.findByText('Movies');
    expect(screen.queryByText('readme.txt')).not.toBeInTheDocument();

    const confirmBtn = screen.getByRole('button', { name: '添加所选目录' });
    expect(confirmBtn).toBeDisabled();

    const checkboxes = screen.getAllByRole('checkbox');
    await user.click(checkboxes[0]);
    expect(screen.getByText('已勾选 1 个文件夹')).toBeInTheDocument();
    expect(confirmBtn).toBeEnabled();

    await user.click(checkboxes[0]);
    expect(screen.getByText('已勾选 0 个文件夹')).toBeInTheDocument();
    expect(confirmBtn).toBeDisabled();

    await user.click(checkboxes[0]);
    const enterBtns = screen.getAllByRole('button', { name: /进入下级/ });
    await user.click(enterBtns[1]);

    await screen.findByText('Anime');
    const nestedCheckbox = screen.getByRole('checkbox');
    await user.click(nestedCheckbox);
    expect(screen.getByText('已勾选 2 个文件夹')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'My Drive' }));
    await screen.findByText('Movies');

    await user.click(confirmBtn);
    expect(onConfirm).toHaveBeenCalledWith([
      {
        cloud_path: '/Movies',
        cloud_folder_id: 'dir-movies',
        strm_sub_dir: 'Movies',
        local_mount_path: '',
      },
      {
        cloud_path: '/TV/Anime',
        cloud_folder_id: 'dir-anime',
        strm_sub_dir: 'Anime',
        local_mount_path: '',
      },
    ]);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(browseSpy).toHaveBeenCalledTimes(3);
  });

  it('notifies errors on browse failure and supports cancel button', async () => {
    const user = userEvent.setup();
    const onConfirm = vi.fn();
    const onClose = vi.fn();

    vi.spyOn(drivesApi, 'browseTree').mockRejectedValueOnce(new Error('网盘访问失败'));

    render(
      <TaskDirPickerModal driveId="drv-2" driveName="" onConfirm={onConfirm} onClose={onClose} />
    );

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '网盘访问失败' })
      );
    });
    expect(screen.getByText('当前目录无子文件夹')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: '取消' }));
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it('falls back to driveId for root label when navigating subfolders and breadcrumbs with empty driveName', async () => {
    const user = userEvent.setup();
    const browseSpy = vi
      .spyOn(drivesApi, 'browseTree')
      .mockResolvedValueOnce({
        parent_id: 'drv-empty',
        current_path: '/',
        items: [
          makeNode({ id: 'dir-sub', name: 'Sub', drive_id: 'drv-empty', parent_id: 'drv-empty' }),
        ],
      })
      .mockResolvedValueOnce({
        parent_id: 'dir-sub',
        current_path: '/Sub',
        items: [],
      })
      .mockResolvedValueOnce({
        parent_id: 'drv-empty',
        current_path: '/',
        items: [
          makeNode({ id: 'dir-sub', name: 'Sub', drive_id: 'drv-empty', parent_id: 'drv-empty' }),
        ],
      });

    render(
      <TaskDirPickerModal driveId="drv-empty" driveName="" onConfirm={vi.fn()} onClose={vi.fn()} />
    );

    await screen.findByText('Sub');
    await user.click(screen.getByRole('button', { name: /进入下级/ }));
    expect(await screen.findByText('当前目录无子文件夹')).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'drv-empty' }));
    await screen.findByText('Sub');
    expect(browseSpy).toHaveBeenCalledTimes(3);
  });

  it('skips browsing when closed and exposes live status count with zero axe violations when open', async () => {
    const browseSpy = vi.spyOn(drivesApi, 'browseTree').mockResolvedValue({
      parent_id: 'drv-a11y',
      current_path: '/',
      items: [
        makeNode({ id: 'dir-1', name: 'Media', drive_id: 'drv-a11y', parent_id: 'drv-a11y' }),
      ],
    });

    const { rerender } = render(
      <TaskDirPickerModal
        open={false}
        driveId="drv-a11y"
        driveName="Media Drive"
        onConfirm={vi.fn()}
        onClose={vi.fn()}
      />
    );
    expect(browseSpy).not.toHaveBeenCalled();

    rerender(
      <TaskDirPickerModal
        open
        driveId="drv-a11y"
        driveName="Media Drive"
        onConfirm={vi.fn()}
        onClose={vi.fn()}
      />
    );

    await screen.findByText('Media');
    expect(browseSpy).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('status')).toHaveTextContent('已勾选 0 个文件夹');

    const dialog = screen.getByRole('dialog');
    const results = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('aborts in-flight browseTree requests on close and normalizes trailing slashes in picked paths', async () => {
    const user = userEvent.setup();
    let capturedSignal: AbortSignal | undefined;
    let rejectPending!: (err: Error) => void;
    const onConfirm = vi.fn();

    vi.spyOn(drivesApi, 'browseTree')
      .mockImplementationOnce(
        (_rootId, _parentId, opts) =>
          new Promise((_resolve, reject) => {
            capturedSignal = opts?.signal;
            rejectPending = reject;
          })
      )
      .mockResolvedValueOnce({
        parent_id: 'drv-norm',
        current_path: '/Media/',
        items: [
          makeNode({ id: 'dir-1', name: 'Movies', drive_id: 'drv-norm', parent_id: 'drv-norm' }),
        ],
      });

    const { rerender } = render(
      <TaskDirPickerModal
        open
        driveId="drv-norm"
        driveName="Norm Drive"
        onConfirm={onConfirm}
        onClose={vi.fn()}
      />
    );

    expect(capturedSignal?.aborted).toBe(false);

    rerender(
      <TaskDirPickerModal
        open={false}
        driveId="drv-norm"
        driveName="Norm Drive"
        onConfirm={onConfirm}
        onClose={vi.fn()}
      />
    );
    expect(capturedSignal?.aborted).toBe(true);

    rejectPending(new Error('stale browse error'));
    await Promise.resolve();
    expect(getToasts()).toEqual([]);

    rerender(
      <TaskDirPickerModal
        open
        driveId="drv-norm"
        driveName="Norm Drive"
        onConfirm={onConfirm}
        onClose={vi.fn()}
      />
    );

    await screen.findByText('Movies');
    await user.click(screen.getByRole('checkbox'));
    await user.click(screen.getByRole('button', { name: '添加所选目录' }));
    expect(onConfirm).toHaveBeenCalledWith([
      expect.objectContaining({
        cloud_path: '/Media/Movies',
        cloud_folder_id: 'dir-1',
      }),
    ]);
  });
});
