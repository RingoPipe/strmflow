import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import type { FmLocalOrganizeResp } from '../../../types';
import { LocalOrganizeModal } from './LocalOrganizeModal';

function makeOrganizeResp(overrides: Partial<FmLocalOrganizeResp> = {}): FmLocalOrganizeResp {
  return {
    root_path: '/data/strm',
    dry_run: true,
    empty_dirs: 0,
    orphan_metas: 0,
    zero_files: 0,
    deleted_total: 0,
    items: [],
    errors: [],
    ...overrides,
  };
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('LocalOrganizeModal', () => {
  it('renders accessible dialog, shows loading state, and renders empty state when directory is clean', async () => {
    let resolveScan!: (resp: FmLocalOrganizeResp) => void;
    const organizeSpy = vi.spyOn(fileManagerApi, 'fmLocalOrganize').mockImplementationOnce(
      () =>
        new Promise<FmLocalOrganizeResp>((resolve) => {
          resolveScan = resolve;
        })
    );

    render(
      <LocalOrganizeModal
        rootPath="/data/strm"
        onClose={vi.fn()}
        onDone={vi.fn()}
        notify={vi.fn()}
      />
    );

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByText('本地目录整理（先预演 · 再清理）')).toBeInTheDocument();
    expect(screen.getByText('扫描目录：/data/strm')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeInTheDocument();

    // Loading state disables re-scan and clean buttons
    expect(screen.getByRole('button', { name: /重新预演/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /确认清理 \(0\)/ })).toBeDisabled();

    resolveScan(makeOrganizeResp());

    expect(await screen.findByText('当前目录非常干净，没有需要清理的项')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /重新预演/ })).toBeEnabled();
    expect(screen.getByRole('button', { name: /确认清理 \(0\)/ })).toBeDisabled();
    expect(organizeSpy).toHaveBeenCalledWith({
      root_path: '/data/strm',
      dry_run: true,
      clean_empty_dirs: true,
      clean_orphan_metas: true,
      clean_zero_files: true,
    });
  });

  it('passes updated option flags on re-scan, renders all item kinds, and executes live cleanup', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const onDone = vi.fn();

    let resolveLive!: (resp: FmLocalOrganizeResp) => void;
    const organizeSpy = vi
      .spyOn(fileManagerApi, 'fmLocalOrganize')
      .mockResolvedValueOnce(
        makeOrganizeResp({
          dry_run: true,
          empty_dirs: 1,
          orphan_metas: 1,
          zero_files: 1,
          items: [
            { path: '/data/strm/Empty', kind: 'empty_dir', detail: '空目录' },
            { path: '/data/strm/Orphan.nfo', kind: 'orphan_meta', detail: '孤儿元数据' },
            { path: '/data/strm/Broken.strm', kind: 'zero_file', detail: '0 字节文件' },
          ],
        })
      )
      .mockResolvedValueOnce(
        makeOrganizeResp({
          dry_run: true,
          empty_dirs: 0,
          orphan_metas: 1,
          zero_files: 0,
          items: [{ path: '/data/strm/Orphan.nfo', kind: 'orphan_meta', detail: '孤儿元数据' }],
        })
      )
      .mockImplementationOnce(
        () =>
          new Promise<FmLocalOrganizeResp>((resolve) => {
            resolveLive = resolve;
          })
      );

    render(
      <LocalOrganizeModal rootPath="/data/strm" onClose={vi.fn()} onDone={onDone} notify={notify} />
    );

    expect(await screen.findByText('/data/strm/Empty')).toBeInTheDocument();
    expect(screen.getByText('/data/strm/Orphan.nfo')).toBeInTheDocument();
    expect(screen.getByText('/data/strm/Broken.strm')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /确认清理 \(3\)/ })).toBeEnabled();

    // Uncheck empty dirs and zero files, then re-scan
    await user.click(screen.getByLabelText('清理空目录'));
    await user.click(screen.getByLabelText('清理 0 字节残缺文件'));
    await user.click(screen.getByRole('button', { name: /重新预演/ }));

    await waitFor(() => {
      expect(organizeSpy).toHaveBeenNthCalledWith(2, {
        root_path: '/data/strm',
        dry_run: true,
        clean_empty_dirs: false,
        clean_orphan_metas: true,
        clean_zero_files: false,
      });
    });

    const cleanBtn = await screen.findByRole('button', { name: /确认清理 \(1\)/ });
    expect(cleanBtn).toBeEnabled();

    // Execute live cleanup and inspect in-flight button text
    await user.click(cleanBtn);
    expect(screen.getByRole('button', { name: '后台运行并关闭' })).toBeInTheDocument();
    expect(cleanBtn).toBeDisabled();

    resolveLive(
      makeOrganizeResp({
        dry_run: false,
        orphan_metas: 1,
        deleted_total: 1,
        items: [{ path: '/data/strm/Orphan.nfo', kind: 'orphan_meta', detail: '孤儿元数据' }],
      })
    );

    expect(await screen.findByText('已实际清理 1 个项目。')).toBeInTheDocument();
    expect(notify).toHaveBeenCalledWith('success', '本地目录整理完成：已清理 1 项');
    expect(onDone).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: /确认清理 \(1\)/ })).toBeDisabled();
  });

  it('notifies errors when dry-run scan or live cleanup fails', async () => {
    const user = userEvent.setup();
    const notify = vi.fn();
    const onDone = vi.fn();

    vi.spyOn(fileManagerApi, 'fmLocalOrganize')
      .mockRejectedValueOnce(new Error('目录无权限'))
      .mockResolvedValueOnce(
        makeOrganizeResp({
          dry_run: true,
          empty_dirs: 1,
          items: [{ path: '/data/strm/Empty', kind: 'empty_dir', detail: '空目录' }],
        })
      )
      .mockRejectedValueOnce(new Error('删除失败'));

    render(
      <LocalOrganizeModal rootPath="/data/strm" onClose={vi.fn()} onDone={onDone} notify={notify} />
    );

    await waitFor(() => {
      expect(notify).toHaveBeenCalledWith('error', '目录无权限');
    });

    await user.click(screen.getByRole('button', { name: /重新预演/ }));
    const cleanBtn = await screen.findByRole('button', { name: /确认清理 \(1\)/ });
    await user.click(cleanBtn);

    await waitFor(() => {
      expect(notify).toHaveBeenCalledWith('error', '删除失败');
    });
    expect(onDone).not.toHaveBeenCalled();
  });
});
