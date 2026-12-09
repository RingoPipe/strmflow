import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import { installFetchRouter, jsonResponse, makeApproval } from '../../test/fixtures';
import { DeleteApprovalsModal } from './DeleteApprovalsModal';
import { ToastViewport } from './ToastViewport';

describe('DeleteApprovalsModal', () => {
  it('renders nothing when closed and shows empty state when open with no pending approvals', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onRefreshApprovals = vi.fn().mockResolvedValue(undefined);

    const { rerender } = render(
      <DeleteApprovalsModal
        open={false}
        approvals={[]}
        onClose={onClose}
        onRefreshApprovals={onRefreshApprovals}
      />
    );

    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    rerender(
      <DeleteApprovalsModal
        open
        approvals={[]}
        onClose={onClose}
        onRefreshApprovals={onRefreshApprovals}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (0)' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(within(dialog).getByText('暂无待确认的删除批次')).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: '全部忽略' })).not.toBeInTheDocument();

    const axeResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    await user.click(within(dialog).getByRole('button', { name: '关闭' }));
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('lists pending approvals with path details, truncates beyond 100 items, and supports Escape / close button', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onRefreshApprovals = vi.fn().mockResolvedValue(undefined);

    const manyStrmPaths = Array.from({ length: 102 }, (_, i) => `/data/strm/Movies/File_${i}.strm`);
    const approval = makeApproval({
      id: 'batch-overflow',
      task_name: 'Movies Sync',
      reason: '净删除数量超过阈值 (103 > 100)',
      delete_folder_paths: ['/data/strm/Movies/OldDir'],
      delete_strm_paths: manyStrmPaths,
    });

    render(
      <DeleteApprovalsModal
        open
        approvals={[approval]}
        onClose={onClose}
        onRefreshApprovals={onRefreshApprovals}
      />
    );

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (1)' });
    expect(within(dialog).getByText('Movies Sync')).toBeInTheDocument();
    expect(within(dialog).getByText('净删除数量超过阈值 (103 > 100)')).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: '全部忽略' })).not.toBeInTheDocument();

    // Expand details and verify formatted entries and truncation indicator
    const summary = within(dialog).getByText('查看拟删除路径明细 (103 项)');
    await user.click(summary);
    expect(within(dialog).getByText('[目录] /data/strm/Movies/OldDir')).toBeInTheDocument();
    expect(within(dialog).getByText('[STRM] /data/strm/Movies/File_0.strm')).toBeInTheDocument();
    expect(within(dialog).getByText('... 其余 3 项已省略')).toBeInTheDocument();

    const axeResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);

    // Pressing Escape invokes onClose
    await user.keyboard('{Escape}');
    expect(onClose).toHaveBeenCalledTimes(1);

    // Header close button also invokes onClose
    await user.click(within(dialog).getByRole('button', { name: '关闭弹窗' }));
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('approves a pending batch, disables controls and blocks closing while busy, and refreshes approvals', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onRefreshApprovals = vi.fn().mockResolvedValue(undefined);

    let resolveApprove!: (value: { strm_deleted: number }) => void;
    const pendingApprove = new Promise<{ strm_deleted: number }>((resolve) => {
      resolveApprove = resolve;
    });

    const calls = installFetchRouter({
      'POST /api/approvals/batch-1/approve': () => pendingApprove,
    });

    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal
          open
          approvals={[makeApproval({ id: 'batch-1', task_name: 'Movies Sync' })]}
          onClose={onClose}
          onRefreshApprovals={onRefreshApprovals}
        />
      </>
    );

    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: '放行执行' }));

    // While request is in-flight, button shows busy label, controls are disabled, and Escape cannot close
    const busyBtn = await within(dialog).findByRole('button', { name: '执行中...' });
    expect(busyBtn).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '忽略' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '关闭' })).toBeDisabled();

    await user.keyboard('{Escape}');
    expect(onClose).not.toHaveBeenCalled();

    resolveApprove({ strm_deleted: 15 });

    await waitFor(() => {
      expect(onRefreshApprovals).toHaveBeenCalledTimes(1);
    });
    expect(calls).toHaveLength(1);
    expect(calls[0]).toMatchObject({ method: 'POST', url: '/api/approvals/batch-1/approve' });
    expect(await screen.findByText('已放行删除 15 个 STRM')).toBeInTheDocument();
  });

  it('rejects a single batch and surfaces errors via alert toast on failure', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onRefreshApprovals = vi.fn().mockResolvedValue(undefined);
    let failReject = true;

    const calls = installFetchRouter({
      'DELETE /api/approvals/batch-1': () => {
        if (failReject) {
          return jsonResponse({ error: '批次已过期' }, 400);
        }
        return { ok: true };
      },
    });

    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal
          open
          approvals={[makeApproval({ id: 'batch-1', task_name: 'Movies Sync' })]}
          onClose={onClose}
          onRefreshApprovals={onRefreshApprovals}
        />
      </>
    );

    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: '忽略' }));

    const alertRegion = screen.getByTestId('toast-alert-region');
    await waitFor(() => {
      expect(alertRegion).toHaveTextContent('批次已过期');
    });
    expect(onRefreshApprovals).not.toHaveBeenCalled();

    failReject = false;
    await user.click(within(dialog).getByRole('button', { name: '忽略' }));

    await waitFor(() => {
      expect(onRefreshApprovals).toHaveBeenCalledTimes(1);
    });
    expect(calls.filter((c) => c.method === 'DELETE')).toHaveLength(2);
    expect(screen.getByTestId('toast-status-region')).toHaveTextContent('已忽略该批次');
  });

  it('supports bulk rejecting all pending batches when more than one batch exists', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onRefreshApprovals = vi.fn().mockResolvedValue(undefined);

    const calls = installFetchRouter({
      'DELETE /api/approvals/batch-1': () => ({ ok: true }),
      'DELETE /api/approvals/batch-2': () => ({ ok: true }),
    });

    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal
          open
          approvals={[
            makeApproval({ id: 'batch-1', task_name: 'Movies Sync' }),
            makeApproval({ id: 'batch-2', task_name: 'TV Sync' }),
          ]}
          onClose={onClose}
          onRefreshApprovals={onRefreshApprovals}
        />
      </>
    );

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (2)' });
    await user.click(within(dialog).getByRole('button', { name: '全部忽略' }));

    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(onRefreshApprovals).toHaveBeenCalledTimes(1);
    });

    expect(calls.map((c) => `${c.method} ${c.url}`)).toEqual([
      'DELETE /api/approvals/batch-1',
      'DELETE /api/approvals/batch-2',
    ]);
    expect(screen.getByTestId('toast-status-region')).toHaveTextContent(
      '已忽略全部 2 条待确认批次'
    );
  });
});
