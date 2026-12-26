import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import {
  domainsForCompletedJobs,
  registerJobPollTrigger,
  setAppDomainsStateForTest,
} from '../../stores/appDomainsStore';
import {
  pollActiveJobs,
  resetActiveJobsStore,
  setActiveJobsSnapshot,
} from '../../stores/activeJobsStore';
import { installFetchRouter, jsonResponse, makeApproval } from '../../test/fixtures';
import { DeleteApprovalsModal } from './DeleteApprovalsModal';
import { ToastViewport } from './ToastViewport';

describe('DeleteApprovalsModal', () => {
  it('renders nothing when closed and shows empty state when open with no pending approvals', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    setAppDomainsStateForTest({ approvals: [] });

    const { rerender } = render(<DeleteApprovalsModal open={false} onClose={onClose} />);

    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();

    rerender(<DeleteApprovalsModal open onClose={onClose} />);

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (0)' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(within(dialog).getByText('暂无待处理的审批批次')).toBeInTheDocument();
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

    const manyStrmPaths = Array.from({ length: 102 }, (_, i) => `/data/strm/Movies/File_${i}.strm`);
    const approval = makeApproval({
      id: 'batch-overflow',
      task_name: 'Movies Sync',
      reason: '净删除数量超过阈值 (103 > 100)',
      delete_folder_paths: ['/data/strm/Movies/OldDir'],
      delete_strm_paths: manyStrmPaths,
    });
    setAppDomainsStateForTest({ approvals: [approval] });

    render(<DeleteApprovalsModal open onClose={onClose} />);

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (1)' });
    expect(within(dialog).getByText('Movies Sync')).toBeInTheDocument();
    expect(within(dialog).getByText('净删除数量超过阈值 (103 > 100)')).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: '全部忽略' })).not.toBeInTheDocument();

    // Expand details via DisclosureButton and verify formatted entries and progressive controls
    const toggleBtn = within(dialog).getByRole('button', {
      name: '本次待删路径 (1 目录 · 102 文件)',
    });
    expect(toggleBtn).toHaveAttribute('aria-expanded', 'false');
    await user.click(toggleBtn);
    expect(toggleBtn).toHaveAttribute('aria-expanded', 'true');
    expect(within(dialog).getByText('[目录] /data/strm/Movies/OldDir')).toBeInTheDocument();
    expect(within(dialog).getByText('[STRM] /data/strm/Movies/File_0.strm')).toBeInTheDocument();
    expect(
      within(dialog).queryByText('[STRM] /data/strm/Movies/File_101.strm')
    ).not.toBeInTheDocument();
    expect(within(dialog).getByText('已显示 100 / 103')).toHaveClass('tabular-nums');
    expect(within(dialog).getByRole('button', { name: '再显示 100 条' })).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: '显示全部' })).toBeInTheDocument();

    // Search finds items past index 100
    const searchInput = within(dialog).getByRole('searchbox', { name: '筛选待删路径' });
    await user.type(searchInput, 'File_101');
    expect(within(dialog).getByText('[STRM] /data/strm/Movies/File_101.strm')).toBeInTheDocument();
    expect(within(dialog).getByText('已显示 1 / 1（总计 103）')).toBeInTheDocument();

    // Clear search and test progressive +100 expansion
    await user.clear(searchInput);
    await user.click(within(dialog).getByRole('button', { name: '再显示 100 条' }));
    expect(within(dialog).getByText('[STRM] /data/strm/Movies/File_101.strm')).toBeInTheDocument();
    expect(within(dialog).getByText('已显示 103 / 103')).toBeInTheDocument();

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

  it('supports expand-all for batches with more than 200 pending delete paths', async () => {
    const user = userEvent.setup();
    const manyStrmPaths = Array.from({ length: 250 }, (_, i) => `/data/strm/Shows/Ep_${i}.strm`);
    const approval = makeApproval({
      id: 'batch-250',
      task_name: 'Shows Sync',
      reason: '净删除数量超过阈值',
      delete_folder_paths: [],
      delete_strm_paths: manyStrmPaths,
    });

    setAppDomainsStateForTest({ approvals: [approval] });
    render(<DeleteApprovalsModal open onClose={vi.fn()} />);

    const dialog = await screen.findByRole('dialog');
    await user.click(within(dialog).getByRole('button', { name: '本次待删路径 (250)' }));
    expect(within(dialog).getByText('已显示 100 / 250')).toBeInTheDocument();
    expect(
      within(dialog).queryByText('[STRM] /data/strm/Shows/Ep_249.strm')
    ).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '再显示 100 条' }));
    expect(within(dialog).getByText('已显示 200 / 250')).toBeInTheDocument();
    expect(within(dialog).getByText('[STRM] /data/strm/Shows/Ep_199.strm')).toBeInTheDocument();
    expect(
      within(dialog).queryByText('[STRM] /data/strm/Shows/Ep_249.strm')
    ).not.toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '显示全部' }));
    expect(within(dialog).getByText('已显示 250 / 250')).toBeInTheDocument();
    expect(within(dialog).getByText('[STRM] /data/strm/Shows/Ep_249.strm')).toBeInTheDocument();
  });

  it('previews queued delete_meta_paths and reports deleted metadata count on approve', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onRefreshApprovals = vi.fn().mockResolvedValue(undefined);

    installFetchRouter({
      'POST /api/approvals/batch-meta/approve': () => ({
        strm_deleted: 2,
        meta_deleted_or_gc: 3,
      }),
      'GET /api/approvals': () => {
        onRefreshApprovals();
        return [];
      },
    });

    const approval = makeApproval({
      id: 'batch-meta',
      task_name: 'Anime Sync',
      reason: '净删除数量超过阈值',
      delete_folder_paths: [],
      delete_strm_paths: ['/data/strm/Anime/Ep01.strm', '/data/strm/Anime/Ep02.strm'],
      delete_meta_paths: [
        '/data/strm/Anime/Ep01.nfo',
        '/data/strm/Anime/poster.jpg',
        '/data/strm/Anime/Ep01.zh.srt',
      ],
    });
    setAppDomainsStateForTest({ approvals: [approval] });

    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={onClose} />
      </>
    );

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (1)' });
    const summary = within(dialog).getByText('本次待删路径 (5)');
    await user.click(summary);
    expect(within(dialog).getByText('[STRM] /data/strm/Anime/Ep01.strm')).toBeInTheDocument();
    expect(within(dialog).getByText('[元数据] /data/strm/Anime/Ep01.nfo')).toBeInTheDocument();
    expect(within(dialog).getByText('[元数据] /data/strm/Anime/poster.jpg')).toBeInTheDocument();
    expect(within(dialog).getByText('[元数据] /data/strm/Anime/Ep01.zh.srt')).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: '放行执行' }));
    await waitFor(() => {
      expect(onRefreshApprovals).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByText('已放行删除 2 个 STRM、3 个元数据')).toBeInTheDocument();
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
      'GET /api/approvals': () => {
        onRefreshApprovals();
        return [];
      },
    });
    setAppDomainsStateForTest({
      approvals: [makeApproval({ id: 'batch-1', task_name: 'Movies Sync' })],
    });

    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={onClose} />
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
    expect(calls.filter((c) => c.method === 'POST')).toHaveLength(1);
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
      'GET /api/approvals': () => {
        onRefreshApprovals();
        return [];
      },
    });
    setAppDomainsStateForTest({
      approvals: [makeApproval({ id: 'batch-1', task_name: 'Movies Sync' })],
    });

    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={onClose} />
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
      'GET /api/approvals': () => {
        onRefreshApprovals();
        return [];
      },
    });
    setAppDomainsStateForTest({
      approvals: [
        makeApproval({ id: 'batch-1', task_name: 'Movies Sync' }),
        makeApproval({ id: 'batch-2', task_name: 'TV Sync' }),
      ],
    });

    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={onClose} />
      </>
    );

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (2)' });
    await user.click(within(dialog).getByRole('button', { name: '全部忽略' }));

    await waitFor(() => {
      expect(onClose).toHaveBeenCalledTimes(1);
      expect(onRefreshApprovals).toHaveBeenCalledTimes(1);
    });

    expect(calls.filter((c) => c.method === 'DELETE').map((c) => `${c.method} ${c.url}`)).toEqual([
      'DELETE /api/approvals/batch-1',
      'DELETE /api/approvals/batch-2',
    ]);
    expect(screen.getByTestId('toast-status-region')).toHaveTextContent('已忽略全部 2 条待办批次');
  });

  it('supports selective async download, ignore-all, and mute for oversized_meta batches', async () => {
    resetActiveJobsStore();
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onRefreshApprovals = vi.fn().mockResolvedValue(undefined);
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    const calls = installFetchRouter({
      'POST /api/approvals/meta-1/approve/start': () => ({
        started: true,
        job_id: 'job-meta-1',
        message: '已启动「Anime」后台放行拉取超大元数据，可在顶部进度条查看实时进度或随时停止',
      }),
      'DELETE /api/approvals/meta-1': () => ({ ok: true }),
      'GET /api/approvals': () => {
        onRefreshApprovals();
        return [];
      },
    });

    const oversizedBatch = makeApproval({
      id: 'meta-1',
      kind: 'oversized_meta',
      task_id: 'task-anime',
      task_name: 'Anime',
      reason: '发现 2 个超过 100 MB 上限的元数据文件（合计 1.50 GB）',
      delete_strm_paths: [],
      delete_folder_paths: [],
      oversized_meta_items: [
        {
          item_key: 'f-1',
          rel_path: 'Show/ep1.mka',
          dst_path: '/E/Anime/Show/ep1.mka',
          file_size: 1024 * 1024 * 1024,
          limit_mb: 100,
        },
        {
          item_key: 'f-2',
          rel_path: 'Show/ep2.mka',
          dst_path: '/E/Anime/Show/ep2.mka',
          file_size: 512 * 1024 * 1024,
          limit_mb: 100,
        },
      ],
    });

    setAppDomainsStateForTest({ approvals: [oversizedBatch] });
    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={onClose} />
      </>
    );

    const dialog = await screen.findByRole('dialog', { name: '超大元数据待办 (1)' });
    const pullBtn = within(dialog).getByRole('button', { name: '拉取所选 (0)' });
    expect(pullBtn).toBeDisabled();

    await user.click(within(dialog).getByText('Show/ep1.mka'));
    const enabledPullBtn = within(dialog).getByRole('button', { name: '拉取所选 (1)' });
    expect(enabledPullBtn).toBeEnabled();
    await user.click(enabledPullBtn);

    await waitFor(() => {
      expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);
    });
    expect(calls[0].method).toBe('POST');
    expect(calls[0].url).toBe('/api/approvals/meta-1/approve/start');
    expect(calls[0].body).toEqual({ selected_keys: ['f-1'] });
    expect(onRefreshApprovals).not.toHaveBeenCalled();
    expect(screen.getByTestId('toast-status-region')).toHaveTextContent(
      '已启动「Anime」后台放行拉取超大元数据'
    );
    expect(within(dialog).getByRole('button', { name: '关闭' })).toBeEnabled();
    expect(within(dialog).getByRole('button', { name: '后台执行中...' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '全部忽略' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '不再提醒' })).toBeDisabled();

    act(() => {
      setActiveJobsSnapshot([]);
    });
    await waitFor(() => {
      expect(within(dialog).getByRole('button', { name: '不再提醒' })).toBeEnabled();
    });

    await user.click(within(dialog).getByRole('button', { name: '不再提醒' }));
    await waitFor(() => {
      expect(onRefreshApprovals).toHaveBeenCalledTimes(1);
    });
    expect(calls[1].method).toBe('DELETE');
    expect(calls[1].url).toBe('/api/approvals/meta-1?mute=true');
  });

  it('keeps batch actions disabled while an approval_execute job is active in activeJobsStore', async () => {
    resetActiveJobsStore();
    const oversizedBatch = makeApproval({
      id: 'meta-running',
      kind: 'oversized_meta',
      task_id: 'task-running',
      task_name: 'RunningAnime',
      reason: '发现 1 个超限元数据',
      delete_strm_paths: [],
      delete_folder_paths: [],
      oversized_meta_items: [
        {
          item_key: 'f-run',
          rel_path: 'Show/run.mka',
          dst_path: '/E/RunningAnime/Show/run.mka',
          file_size: 200 * 1024 * 1024,
          limit_mb: 100,
        },
      ],
    });

    setActiveJobsSnapshot([
      {
        id: 'job-running-1',
        kind: 'approval_execute',
        target_id: 'task-running',
        target_name: 'RunningAnime',
        action_label: '放行拉取超大元数据',
        phase: '正在流式下载...',
        processed: 0,
        total: 1,
        started_at: '2026-01-01T00:00:00Z',
        state: 'running',
      },
    ]);

    setAppDomainsStateForTest({ approvals: [oversizedBatch] });
    render(<DeleteApprovalsModal open onClose={vi.fn()} />);

    const dialog = await screen.findByRole('dialog', { name: '超大元数据待办 (1)' });
    expect(within(dialog).getByText('后台执行中')).toBeInTheDocument();
    expect(within(dialog).getByRole('button', { name: '后台执行中...' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '全部忽略' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '不再提醒' })).toBeDisabled();
    expect(within(dialog).getByRole('button', { name: '关闭' })).toBeEnabled();

    act(() => {
      setActiveJobsSnapshot([]);
    });
    await waitFor(() => {
      expect(within(dialog).getByRole('button', { name: '全部忽略' })).toBeEnabled();
      expect(within(dialog).getByRole('button', { name: '不再提醒' })).toBeEnabled();
    });
  });

  it('supports select-all toggle and renders mixed batch badges when circuit-breaker and oversized_meta coexist', async () => {
    const user = userEvent.setup();
    const oversizedBatch = makeApproval({
      id: 'meta-mix',
      kind: 'oversized_meta',
      task_name: 'Anime Mix',
      reason: '发现 2 个超限元数据',
      delete_strm_paths: [],
      delete_folder_paths: [],
      oversized_meta_items: [
        {
          item_key: 'f-a',
          rel_path: 'Show/a.mka',
          dst_path: '/E/Show/a.mka',
          file_size: 200 * 1024 * 1024,
          limit_mb: 100,
        },
        {
          item_key: 'f-b',
          rel_path: 'Show/b.mka',
          dst_path: '/E/Show/b.mka',
          file_size: 300 * 1024 * 1024,
          limit_mb: 100,
        },
      ],
    });
    const deleteBatch = makeApproval({
      id: 'del-mix',
      kind: 'delete_circuit_breaker',
      task_name: 'Movie Mix',
      reason: '触发防炸库熔断',
    });

    setAppDomainsStateForTest({ approvals: [oversizedBatch, deleteBatch] });
    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={vi.fn()} />
      </>
    );

    const dialog = await screen.findByRole('dialog', { name: '待办审批 (2)' });
    expect(within(dialog).getByText('超大元数据')).toBeInTheDocument();
    expect(within(dialog).getByText('熔断删除')).toBeInTheDocument();

    const selectAll = within(dialog).getByLabelText(/全选 \(2 项\)/);
    await user.click(selectAll);
    expect(within(dialog).getByRole('button', { name: '拉取所选 (2)' })).toBeEnabled();
    expect(within(dialog).getByText(/已选 2 项 · 500\.0 MB/)).toBeInTheDocument();

    await user.click(within(dialog).getByLabelText(/取消全选 \(2 项\)/));
    expect(within(dialog).getByRole('button', { name: '拉取所选 (0)' })).toBeDisabled();
  });

  it('refreshes approvals when a background oversized approval finishes before GET /api/jobs/active observes it', async () => {
    resetActiveJobsStore();
    const user = userEvent.setup();
    const onRefreshApprovals = vi.fn().mockResolvedValue(undefined);

    installFetchRouter({
      'POST /api/approvals/meta-fast/approve/start': () => ({
        started: true,
        job_id: 'job-meta-fast',
        message: '已启动「FastAnime」后台放行拉取超大元数据',
      }),
      'GET /api/jobs/active': () => [],
    });

    const oversizedBatch = makeApproval({
      id: 'meta-fast',
      kind: 'oversized_meta',
      task_name: 'FastAnime',
      reason: '发现 1 个超限元数据',
      delete_strm_paths: [],
      delete_folder_paths: [],
      oversized_meta_items: [
        {
          item_key: 'f-fast',
          rel_path: 'Show/fast.mka',
          dst_path: '/E/FastAnime/Show/fast.mka',
          file_size: 120 * 1024 * 1024,
          limit_mb: 100,
        },
      ],
    });

    registerJobPollTrigger(() => {
      void pollActiveJobs({
        onCompletedJobs: (kinds) => {
          if (domainsForCompletedJobs(kinds).includes('approvals')) {
            void onRefreshApprovals();
          }
        },
      });
    });

    setAppDomainsStateForTest({ approvals: [oversizedBatch] });
    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={vi.fn()} />
      </>
    );

    const dialog = await screen.findByRole('dialog', { name: '超大元数据待办 (1)' });
    await user.click(within(dialog).getByText('Show/fast.mka'));
    await user.click(within(dialog).getByRole('button', { name: '拉取所选 (1)' }));

    await waitFor(() => {
      expect(onRefreshApprovals).toHaveBeenCalledTimes(1);
    });
  });

  it('does not leak job tracking when unmounted or session resets while startApproveBatch is in flight', async () => {
    resetActiveJobsStore();
    const user = userEvent.setup();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    let resolveStart!: (value: { started: boolean; job_id: string; message: string }) => void;
    const pendingStart = new Promise<{ started: boolean; job_id: string; message: string }>(
      (resolve) => {
        resolveStart = resolve;
      }
    );

    installFetchRouter({
      'POST /api/approvals/meta-stale/approve/start': () => pendingStart,
      'GET /api/jobs/active': () => [],
    });

    const oversizedBatch = makeApproval({
      id: 'meta-stale',
      kind: 'oversized_meta',
      task_name: 'StaleAnime',
      reason: '发现 1 个超限元数据',
      delete_strm_paths: [],
      delete_folder_paths: [],
      oversized_meta_items: [
        {
          item_key: 'f-stale',
          rel_path: 'Show/stale.mka',
          dst_path: '/E/StaleAnime/Show/stale.mka',
          file_size: 120 * 1024 * 1024,
          limit_mb: 100,
        },
      ],
    });

    setAppDomainsStateForTest({ approvals: [oversizedBatch] });
    const { unmount } = render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={vi.fn()} />
      </>
    );

    const dialog = await screen.findByRole('dialog', { name: '超大元数据待办 (1)' });
    await user.click(within(dialog).getByText('Show/stale.mka'));
    await user.click(within(dialog).getByRole('button', { name: '拉取所选 (1)' }));

    // Simulate logout/401 clearing activeJobsStore and unmounting the modal mid-flight
    resetActiveJobsStore();
    unmount();

    resolveStart({
      started: true,
      job_id: 'job-stale-session',
      message: '已启动后台任务',
    });
    await Promise.resolve();
    await Promise.resolve();

    expect(onTriggerJobPoll).not.toHaveBeenCalled();

    const onCompletedJobs = vi.fn();
    await pollActiveJobs({ onCompletedJobs });
    expect(onCompletedJobs).not.toHaveBeenCalled();
  });

  it('renders structured rule badge and telemetry metrics for sliding-window, ratio, and wipeout breaker metadata', async () => {
    const approvals = [
      makeApproval({
        id: 'win-count',
        task_name: '新番连载',
        reason: 'fallback',
        breaker_meta: {
          rule: 'count',
          current_net_deletes: 1,
          recent_net_deletes: 200,
          window_minutes: 15,
          threshold_count: 200,
          threshold_ratio: 0.15,
          total_existing_strms: 0,
        },
        delete_folder_paths: [],
        delete_strm_paths: ['/mnt2/strm/a.strm'],
      }),
      makeApproval({
        id: 'ratio-hit',
        task_name: '电影库',
        reason: 'fallback',
        breaker_meta: {
          rule: 'ratio',
          current_net_deletes: 180,
          recent_net_deletes: 0,
          window_minutes: 0,
          threshold_count: 200,
          threshold_ratio: 0.3,
          total_existing_strms: 500,
        },
        delete_folder_paths: ['/mnt2/strm/old-dir'],
        delete_strm_paths: [],
      }),
      makeApproval({
        id: 'wipeout-hit',
        task_name: '纪录片',
        reason: 'fallback',
        breaker_meta: {
          rule: 'wipeout',
          current_net_deletes: 120,
          recent_net_deletes: 0,
          window_minutes: 0,
          threshold_count: 200,
          threshold_ratio: 0.3,
          total_existing_strms: 120,
        },
        delete_folder_paths: [],
        delete_strm_paths: ['/mnt2/strm/doc.strm'],
      }),
    ];

    setAppDomainsStateForTest({ approvals });
    render(<DeleteApprovalsModal open onClose={vi.fn()} />);

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (3)' });
    expect(within(dialog).getByText('15m 窗口超限')).toBeInTheDocument();
    expect(within(dialog).getByText('15m 累计 201 / 200')).toBeInTheDocument();
    expect(within(dialog).getByText('本次待删 1')).toBeInTheDocument();
    expect(within(dialog).getByText('前序已删 200')).toBeInTheDocument();
    expect(within(dialog).getAllByText('本次待删路径 (1)')).toHaveLength(2);

    expect(within(dialog).getByText('比例超限')).toBeInTheDocument();
    expect(within(dialog).getByText('净删 180 / 500 (36.0% > 30%)')).toBeInTheDocument();
    expect(within(dialog).getByText('本次待删路径 (1 目录)')).toBeInTheDocument();

    expect(within(dialog).getByText('清空保护')).toBeInTheDocument();
    expect(within(dialog).getByText('拟清空 120 / 120')).toBeInTheDocument();

    const axeResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('refreshes approvals when footer reject-all fails partway through and clears oversized selection after submit', async () => {
    resetActiveJobsStore();
    const user = userEvent.setup();
    const onClose = vi.fn();
    const onRefreshApprovals = vi.fn().mockResolvedValue(undefined);

    installFetchRouter({
      'DELETE /api/approvals/batch-ok': () => ({ ok: true }),
      'DELETE /api/approvals/batch-fail': () => jsonResponse({ error: '第二批忽略失败' }, 500),
      'POST /api/approvals/meta-clear/approve/start': () => ({
        started: true,
        job_id: 'job-meta-clear',
        message: '已启动后台拉取',
      }),
      'GET /api/approvals': () => {
        onRefreshApprovals();
        return [];
      },
    });
    setAppDomainsStateForTest({
      approvals: [
        makeApproval({ id: 'batch-ok', task_name: 'Movies Sync' }),
        makeApproval({ id: 'batch-fail', task_name: 'TV Sync' }),
      ],
    });

    const { unmount } = render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={onClose} />
      </>
    );

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (2)' });
    await user.click(within(dialog).getByRole('button', { name: '全部忽略' }));

    await waitFor(() => {
      expect(onRefreshApprovals).toHaveBeenCalledTimes(1);
    });
    expect(onClose).not.toHaveBeenCalled();
    expect(screen.getByTestId('toast-alert-region')).toHaveTextContent('第二批忽略失败');
    unmount();

    const oversizedBatch = makeApproval({
      id: 'meta-clear',
      kind: 'oversized_meta',
      task_id: 'task-clear',
      task_name: 'ClearAnime',
      reason: '发现 1 个超限元数据',
      delete_strm_paths: [],
      delete_folder_paths: [],
      oversized_meta_items: [
        {
          item_key: 'f-clear',
          rel_path: 'Show/clear.mka',
          dst_path: '/E/ClearAnime/Show/clear.mka',
          file_size: 120 * 1024 * 1024,
          limit_mb: 100,
        },
      ],
    });

    setAppDomainsStateForTest({ approvals: [oversizedBatch] });
    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={vi.fn()} />
      </>
    );

    const metaDialog = await screen.findByRole('dialog', { name: '超大元数据待办 (1)' });
    const checkbox = within(metaDialog).getByRole('checkbox', { name: /Show\/clear\.mka/ });
    await user.click(checkbox);
    expect(checkbox).toBeChecked();

    await user.click(within(metaDialog).getByRole('button', { name: '拉取所选 (1)' }));
    await waitFor(() => {
      expect(checkbox).not.toBeChecked();
    });
  });

  it('suppresses toast, refresh, and close callbacks across all async handlers when unmounted or session resets mid-flight', async () => {
    resetActiveJobsStore();
    const user = userEvent.setup();

    let resolveFooterReject!: (value: { ok: boolean }) => void;
    let resolveOversizedReject!: (value: { ok: boolean }) => void;
    let resolveMute!: (value: { ok: boolean }) => void;
    let resolveApprove!: (value: { strm_deleted: number }) => void;
    let resolveSingleReject!: (value: { ok: boolean }) => void;

    let onApprovalsRefresh = vi.fn();

    installFetchRouter({
      'DELETE /api/approvals/footer-1': () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveFooterReject = resolve;
        }),
      'DELETE /api/approvals/footer-2': () => ({ ok: true }),
      'DELETE /api/approvals/meta-reject': (req) => {
        if (req.url.includes('mute=true')) {
          return new Promise<{ ok: boolean }>((resolve) => {
            resolveMute = resolve;
          });
        }
        return new Promise<{ ok: boolean }>((resolve) => {
          resolveOversizedReject = resolve;
        });
      },
      'POST /api/approvals/del-guard/approve': () =>
        new Promise<{ strm_deleted: number }>((resolve) => {
          resolveApprove = resolve;
        }),
      'DELETE /api/approvals/del-guard': () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveSingleReject = resolve;
        }),
      'GET /api/approvals': () => {
        onApprovalsRefresh();
        return [];
      },
    });

    // Footer reject-all: session reset mid-flight stops loop, skips notify/onClose/refresh
    const footerClose = vi.fn();
    onApprovalsRefresh = vi.fn();
    setAppDomainsStateForTest({
      approvals: [
        makeApproval({ id: 'footer-1', task_name: 'Batch 1' }),
        makeApproval({ id: 'footer-2', task_name: 'Batch 2' }),
      ],
    });
    const footerView = render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={footerClose} />
      </>
    );

    const footerDialog = await screen.findByRole('dialog', {
      name: '防炸库熔断 · 待确认删除 (2)',
    });
    await user.click(within(footerDialog).getByRole('button', { name: '全部忽略' }));
    resetActiveJobsStore();
    resolveFooterReject({ ok: true });
    await Promise.resolve();
    await Promise.resolve();
    expect(footerClose).not.toHaveBeenCalled();
    expect(onApprovalsRefresh).not.toHaveBeenCalled();
    expect(screen.getByTestId('toast-status-region')).toHaveTextContent('');
    footerView.unmount();

    // Oversized reject-all & mute: unmount mid-flight suppresses callbacks
    const oversizedBatch = makeApproval({
      id: 'meta-reject',
      kind: 'oversized_meta',
      task_name: 'Meta Guard',
      reason: '超限',
      delete_strm_paths: [],
      delete_folder_paths: [],
      oversized_meta_items: [],
    });

    onApprovalsRefresh = vi.fn();
    setAppDomainsStateForTest({ approvals: [oversizedBatch] });
    const metaRejectView = render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={vi.fn()} />
      </>
    );
    await user.click(
      within(await screen.findByRole('dialog')).getByRole('button', { name: '全部忽略' })
    );
    metaRejectView.unmount();
    resolveOversizedReject({ ok: true });
    await Promise.resolve();
    await Promise.resolve();
    expect(onApprovalsRefresh).not.toHaveBeenCalled();

    onApprovalsRefresh = vi.fn();
    setAppDomainsStateForTest({ approvals: [oversizedBatch] });
    const metaMuteView = render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={vi.fn()} />
      </>
    );
    await user.click(
      within(await screen.findByRole('dialog')).getByRole('button', { name: '不再提醒' })
    );
    resetActiveJobsStore();
    resolveMute({ ok: true });
    await Promise.resolve();
    await Promise.resolve();
    expect(onApprovalsRefresh).not.toHaveBeenCalled();
    metaMuteView.unmount();

    // Circuit-breaker approve & reject: unmount/session reset mid-flight suppresses callbacks
    onApprovalsRefresh = vi.fn();
    setAppDomainsStateForTest({
      approvals: [makeApproval({ id: 'del-guard', task_name: 'Delete Guard' })],
    });
    const approveView = render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={vi.fn()} />
      </>
    );
    await user.click(
      within(await screen.findByRole('dialog')).getByRole('button', { name: '放行执行' })
    );
    approveView.unmount();
    resolveApprove({ strm_deleted: 5 });
    await Promise.resolve();
    await Promise.resolve();
    expect(onApprovalsRefresh).not.toHaveBeenCalled();

    onApprovalsRefresh = vi.fn();
    setAppDomainsStateForTest({
      approvals: [makeApproval({ id: 'del-guard', task_name: 'Delete Guard' })],
    });
    const singleRejectView = render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={vi.fn()} />
      </>
    );
    await user.click(
      within(await screen.findByRole('dialog')).getByRole('button', { name: '忽略' })
    );
    resetActiveJobsStore();
    resolveSingleReject({ ok: true });
    await Promise.resolve();
    await Promise.resolve();
    expect(onApprovalsRefresh).not.toHaveBeenCalled();
    singleRejectView.unmount();
  });

  it('renders Emby Webhook origin badge for structured source and legacy prefix, and falls back on unknown rule or zero-baseline ratio', async () => {
    const approvals = [
      makeApproval({
        id: 'emby-structured',
        task_name: 'Movies Emby',
        reason: 'Emby Webhook 删除同步：比例熔断',
        breaker_meta: {
          rule: 'ratio',
          source: 'emby_webhook',
          current_net_deletes: 10,
          recent_net_deletes: 90,
          window_minutes: 15,
          threshold_count: 200,
          threshold_ratio: 0.15,
          total_existing_strms: 100,
        },
        delete_folder_paths: [],
        delete_strm_paths: ['/mnt/strm/movie.strm'],
      }),
      makeApproval({
        id: 'emby-legacy',
        task_name: 'Shows Legacy',
        reason: 'Emby Webhook 删除同步：旧版纯文本原因',
        breaker_meta: null,
        delete_folder_paths: [],
        delete_strm_paths: ['/mnt/strm/show.strm'],
      }),
      makeApproval({
        id: 'unknown-rule',
        task_name: 'Future Rule Task',
        reason: '未知规则纯文本回退说明',
        breaker_meta: {
          rule: 'future_v2_rule',
          current_net_deletes: 15,
          recent_net_deletes: 0,
          window_minutes: 0,
          threshold_count: 200,
          threshold_ratio: 0.15,
          total_existing_strms: 100,
        },
        delete_folder_paths: [],
        delete_strm_paths: ['/mnt/strm/future.strm'],
      }),
      makeApproval({
        id: 'zero-baseline-ratio',
        task_name: 'Zero Baseline Task',
        reason: '零基线比例熔断回退说明',
        breaker_meta: {
          rule: 'ratio',
          current_net_deletes: 60,
          recent_net_deletes: 0,
          window_minutes: 0,
          threshold_count: 200,
          threshold_ratio: 0.15,
          total_existing_strms: 0,
        },
        delete_folder_paths: [],
        delete_strm_paths: ['/mnt/strm/zero.strm'],
      }),
    ];

    setAppDomainsStateForTest({ approvals });
    render(<DeleteApprovalsModal open onClose={vi.fn()} />);

    const dialog = await screen.findByRole('dialog', { name: '防炸库熔断 · 待确认删除 (4)' });
    const embyBadges = within(dialog).getAllByText('Emby Webhook');
    expect(embyBadges).toHaveLength(2);
    for (const badge of embyBadges) {
      expect(badge).toHaveClass('border-border-info', 'bg-surface-info', 'text-ink-info');
    }

    expect(within(dialog).getByText('15m 比例超限')).toBeInTheDocument();
    expect(within(dialog).getByText('15m 累计 100 / 100 (100.0% > 15%)')).toBeInTheDocument();

    expect(within(dialog).getByText('Emby Webhook 删除同步：旧版纯文本原因')).toBeInTheDocument();
    expect(within(dialog).getByText('未知规则纯文本回退说明')).toBeInTheDocument();
    expect(within(dialog).getByText('零基线比例熔断回退说明')).toBeInTheDocument();
    expect(within(dialog).queryByText('数量超限')).not.toBeInTheDocument();
    expect(within(dialog).queryByText(/\b0\.0%/)).not.toBeInTheDocument();

    const axeResults = await axe.run(dialog, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(axeResults.violations).toEqual([]);
  });

  it('renders media_migration batches inside the modal and submits selected migration keys', async () => {
    resetActiveJobsStore();
    const user = userEvent.setup();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    const calls = installFetchRouter({
      'POST /api/approvals/mig-1/approve/start': () => ({
        started: true,
        job_id: 'job-mig-1',
        message: '已启动后台媒体迁移',
      }),
    });

    const migrationBatch = makeApproval({
      id: 'mig-1',
      kind: 'media_migration',
      task_id: 'task-mig',
      task_name: '归档规则: 完结归档',
      reason: '命中 1 项可迁移媒体',
      delete_strm_paths: [],
      delete_folder_paths: [],
      media_migration_items: [
        {
          item_key: 'season:f1:1',
          rule_id: 'r1',
          rule_name: '完结归档',
          src_task_id: 't1',
          dst_task_id: 't2',
          dst_subpath: '',
          folder_id: 'f1',
          title: '葬送的芙莉莲 · Season 1',
          granularity: 'season',
          season_number: 1,
          season_folder_id: 'sf1',
          season_folder_name: 'Season 1',
          summary: 'Season 1 完结',
          conflict_policy: 'skip_existing',
          refresh_emby: true,
          refresh_rclone: true,
        },
      ],
    });

    setAppDomainsStateForTest({ approvals: [migrationBatch] });
    render(
      <>
        <ToastViewport />
        <DeleteApprovalsModal open onClose={vi.fn()} />
      </>
    );

    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText('自动归档审批')).toBeInTheDocument();
    expect(within(dialog).getByText('葬送的芙莉莲 · Season 1')).toBeInTheDocument();

    await user.click(within(dialog).getByRole('button', { name: /放行迁移 \(1\)/ }));
    await waitFor(() => {
      expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);
    });
    expect(calls[0]).toMatchObject({
      method: 'POST',
      url: '/api/approvals/mig-1/approve/start',
      body: { selected_keys: ['season:f1:1'] },
    });
  });
});
