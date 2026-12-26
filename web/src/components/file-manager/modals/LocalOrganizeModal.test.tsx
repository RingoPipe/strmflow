import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { fileManagerApi } from '../../../api/filemanager';
import type { FmLocalOrganizeResp } from '../../../types/filemanager';
import { LocalOrganizeModal } from './LocalOrganizeModal';
import { getToasts } from '../../../stores/toastStore';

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

    render(<LocalOrganizeModal rootPath="/data/strm" onClose={vi.fn()} onDone={vi.fn()} />);

    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(screen.getByText('本地目录整理（先预演 · 再清理）')).toBeInTheDocument();
    expect(screen.getByText('扫描目录：/data/strm')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '关闭弹窗' })).toBeInTheDocument();

    // Loading state renders KPI + list skeletons and disables re-scan and clean buttons
    expect(screen.getAllByRole('status').length).toBeGreaterThanOrEqual(4);
    expect(dialog.querySelectorAll('.skeleton-shimmer').length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: /重新预演/ })).toBeDisabled();
    expect(screen.getByRole('button', { name: /确认清理 \(0\)/ })).toBeDisabled();

    resolveScan(makeOrganizeResp());

    expect(await screen.findByText('当前目录非常干净，没有需要清理的项')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /重新预演/ })).toBeEnabled();
    expect(screen.getByRole('button', { name: /确认清理 \(0\)/ })).toBeDisabled();
    expect(organizeSpy).toHaveBeenCalledWith(
      {
        root_path: '/data/strm',
        dry_run: true,
        clean_empty_dirs: true,
        clean_orphan_metas: true,
        clean_zero_files: true,
      },
      { signal: expect.any(AbortSignal) }
    );
  });

  it('invalidates stale preview on option change, aborts superseded dry-run, and executes live cleanup', async () => {
    const user = userEvent.setup();
    const onDone = vi.fn();

    let resolveSecondDryRun!: (resp: FmLocalOrganizeResp) => void;
    let resolveThirdDryRun!: (resp: FmLocalOrganizeResp) => void;
    let resolveLive!: (resp: FmLocalOrganizeResp) => void;
    const dryRunSignals: Array<AbortSignal | undefined> = [];

    const organizeSpy = vi
      .spyOn(fileManagerApi, 'fmLocalOrganize')
      .mockImplementationOnce((_payload, opts) => {
        dryRunSignals.push(opts?.signal);
        return Promise.resolve(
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
        );
      })
      .mockImplementationOnce((_payload, opts) => {
        dryRunSignals.push(opts?.signal);
        return new Promise<FmLocalOrganizeResp>((resolve) => {
          resolveSecondDryRun = resolve;
        });
      })
      .mockImplementationOnce((_payload, opts) => {
        dryRunSignals.push(opts?.signal);
        return new Promise<FmLocalOrganizeResp>((resolve) => {
          resolveThirdDryRun = resolve;
        });
      })
      .mockImplementationOnce((_payload, opts) => {
        expect(opts).toBeUndefined();
        return new Promise<FmLocalOrganizeResp>((resolve) => {
          resolveLive = resolve;
        });
      });

    render(<LocalOrganizeModal rootPath="/data/strm" onClose={vi.fn()} onDone={onDone} />);

    expect(await screen.findByText('/data/strm/Empty')).toBeInTheDocument();
    expect(screen.getByText('/data/strm/Orphan.nfo')).toBeInTheDocument();
    expect(screen.getByText('/data/strm/Broken.strm')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /确认清理 \(3\)/ })).toBeEnabled();

    // Unchecking empty dirs immediately invalidates stale report and disables confirm button
    await user.click(screen.getByLabelText('清理空目录'));
    expect(screen.getByRole('button', { name: /确认清理 \(0\)/ })).toBeDisabled();
    expect(screen.queryByText('/data/strm/Empty')).not.toBeInTheDocument();
    expect(dryRunSignals[1]?.aborted).toBe(false);

    // Unchecking zero files aborts the superseded dry-run and starts a new preview scan
    await user.click(screen.getByLabelText('清理 0 字节残缺文件'));
    expect(dryRunSignals[1]?.aborted).toBe(true);
    expect(dryRunSignals[2]?.aborted).toBe(false);
    expect(screen.getByRole('button', { name: /确认清理 \(0\)/ })).toBeDisabled();

    // Late response from the aborted dry-run must be ignored
    resolveSecondDryRun(
      makeOrganizeResp({
        dry_run: true,
        orphan_metas: 9,
        items: [{ path: '/data/strm/Stale.nfo', kind: 'orphan_meta', detail: '孤儿元数据' }],
      })
    );

    resolveThirdDryRun(
      makeOrganizeResp({
        dry_run: true,
        empty_dirs: 0,
        orphan_metas: 1,
        zero_files: 0,
        items: [{ path: '/data/strm/Orphan.nfo', kind: 'orphan_meta', detail: '孤儿元数据' }],
      })
    );

    await waitFor(() => {
      expect(organizeSpy).toHaveBeenNthCalledWith(
        3,
        {
          root_path: '/data/strm',
          dry_run: true,
          clean_empty_dirs: false,
          clean_orphan_metas: true,
          clean_zero_files: false,
        },
        { signal: expect.any(AbortSignal) }
      );
    });

    const cleanBtn = await screen.findByRole('button', { name: /确认清理 \(1\)/ });
    expect(cleanBtn).toBeEnabled();
    expect(screen.queryByText('/data/strm/Stale.nfo')).not.toBeInTheDocument();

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
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'success', text: '本地目录整理完成：已清理 1 项' })
    );
    expect(onDone).toHaveBeenCalledTimes(1);
    expect(screen.getByRole('button', { name: /确认清理 \(1\)/ })).toBeDisabled();
  });

  it('aborts dry-run on unmount but preserves background live cleanup when closing modal', async () => {
    const user = userEvent.setup();
    const onDone = vi.fn();

    let dryRunSignal: AbortSignal | undefined;
    const abortOnlySpy = vi
      .spyOn(fileManagerApi, 'fmLocalOrganize')
      .mockImplementationOnce((_payload, opts) => {
        dryRunSignal = opts?.signal;
        return new Promise<FmLocalOrganizeResp>(() => {});
      });

    const firstRender = render(
      <LocalOrganizeModal rootPath="/data/strm" onClose={vi.fn()} onDone={vi.fn()} />
    );
    expect(dryRunSignal?.aborted).toBe(false);
    firstRender.unmount();
    expect(dryRunSignal?.aborted).toBe(true);
    abortOnlySpy.mockRestore();

    let resolveLive!: (resp: FmLocalOrganizeResp) => void;
    let liveOpts: { signal?: AbortSignal } | undefined;
    vi.spyOn(fileManagerApi, 'fmLocalOrganize')
      .mockResolvedValueOnce(
        makeOrganizeResp({
          dry_run: true,
          empty_dirs: 2,
          items: [{ path: '/data/strm/Empty', kind: 'empty_dir', detail: '空目录' }],
        })
      )
      .mockImplementationOnce((_payload, opts) => {
        liveOpts = opts;
        return new Promise<FmLocalOrganizeResp>((resolve) => {
          resolveLive = resolve;
        });
      });

    const onClose = vi.fn();
    const { unmount } = render(
      <LocalOrganizeModal rootPath="/data/strm" onClose={onClose} onDone={onDone} />
    );

    const cleanBtn = await screen.findByRole('button', { name: /确认清理 \(2\)/ });
    await user.click(cleanBtn);
    expect(liveOpts).toBeUndefined();

    await user.click(screen.getByRole('button', { name: '后台运行并关闭' }));
    expect(onClose).toHaveBeenCalledTimes(1);
    unmount();

    resolveLive(
      makeOrganizeResp({
        dry_run: false,
        deleted_total: 2,
      })
    );

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'success', text: '本地目录整理完成：已清理 2 项' })
      );
      expect(onDone).toHaveBeenCalledTimes(1);
    });
  });

  it('notifies errors when dry-run scan or live cleanup fails', async () => {
    const user = userEvent.setup();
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

    render(<LocalOrganizeModal rootPath="/data/strm" onClose={vi.fn()} onDone={onDone} />);

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '目录无权限' })
      );
    });

    await user.click(screen.getByRole('button', { name: /重新预演/ }));
    const cleanBtn = await screen.findByRole('button', { name: /确认清理 \(1\)/ });
    await user.click(cleanBtn);

    await waitFor(() => {
      expect(getToasts()).toContainEqual(
        expect.objectContaining({ type: 'error', text: '删除失败' })
      );
    });
    expect(onDone).not.toHaveBeenCalled();
  });

  it('exposes labeled scrollable region, status live banner on completion, and passes axe-core', async () => {
    const user = userEvent.setup();
    vi.spyOn(fileManagerApi, 'fmLocalOrganize')
      .mockResolvedValueOnce(
        makeOrganizeResp({
          dry_run: true,
          empty_dirs: 1,
          items: [{ path: '/data/strm/Empty', kind: 'empty_dir', detail: '空目录' }],
        })
      )
      .mockResolvedValueOnce(
        makeOrganizeResp({
          dry_run: false,
          empty_dirs: 1,
          deleted_total: 1,
          items: [{ path: '/data/strm/Empty', kind: 'empty_dir', detail: '空目录' }],
        })
      );

    render(<LocalOrganizeModal rootPath="/data/strm" onClose={vi.fn()} onDone={vi.fn()} />);

    expect(await screen.findByText('/data/strm/Empty')).toBeInTheDocument();
    expect(screen.getByRole('region', { name: '目录整理预演结果列表' })).toBeInTheDocument();

    const dryRunAxe = await axe.run(screen.getByRole('dialog'), {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(dryRunAxe.violations).toEqual([]);

    await user.click(screen.getByRole('button', { name: /确认清理 \(1\)/ }));
    const statusBanner = await screen.findByRole('status');
    expect(statusBanner).toHaveTextContent('已实际清理 1 个项目。');
  });
});
