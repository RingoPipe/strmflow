import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { SyncExecutionStats } from '../../types/tasks';
import { ExecutionBatchesMobileList } from './ExecutionBatchesMobileList';

function makeStats(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Movies Sync',
    mode: 'RealtimeWebhook',
    dry_run: false,
    duration_ms: 1500,
    strm_created: 0,
    strm_updated: 0,
    strm_deleted: 0,
    folders_fast_deleted: 0,
    meta_downloaded: 0,
    meta_uploaded: 0,
    meta_deleted_or_gc: 0,
    duplicate_siblings_spared: 0,
    wash_upgrades_refreshed: 0,
    circuit_breaker_triggered: false,
    pending_approval_id: null,
    sample_actions: [],
    errors: [],
    ...overrides,
  };
}

describe('ExecutionBatchesMobileList', () => {
  it('renders loading skeleton cards when loading is true', () => {
    render(
      <ExecutionBatchesMobileList
        loading={true}
        emptyMessage="暂无执行记录"
        filteredHistory={[]}
        onSelectDetail={vi.fn()}
      />
    );

    expect(screen.getByRole('status')).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByText('加载执行记录...')).toBeInTheDocument();
  });

  it('renders empty message when there are no execution records', () => {
    render(
      <ExecutionBatchesMobileList
        loading={false}
        emptyMessage="当前筛选条件下暂无有效变更"
        filteredHistory={[]}
        onSelectDetail={vi.fn()}
      />
    );

    expect(screen.getByText('当前筛选条件下暂无有效变更')).toBeInTheDocument();
  });

  it('renders rich and no-op mobile cards, handles card/button clicks without double firing, and passes axe audit', async () => {
    const user = userEvent.setup();
    const onSelectDetail = vi.fn();

    const richStats = makeStats({
      task_name: 'Movies Sync',
      mode: 'full_tree',
      dry_run: true,
      strm_created: 3,
      strm_updated: 1,
      strm_deleted: 2,
      folders_fast_deleted: 1,
      meta_downloaded: 2,
      meta_deleted_or_gc: 4,
      meta_oversize_skipped: 2,
      duplicate_siblings_spared: 1,
      errors: ['timeout'],
      sample_actions: ['[+STRM] Movies/Dune (2024).strm'],
      duration_ms: 2350,
    });
    const noopStats = makeStats({
      task_name: 'Shows Sync',
      mode: 'ScheduledIncremental',
      duration_ms: 420,
    });

    const ts1 = '2026-01-02T10:20:30Z';
    const ts2 = '2026-01-02T09:00:00Z';

    const { container } = render(
      <ExecutionBatchesMobileList
        loading={false}
        emptyMessage="暂无执行记录"
        filteredHistory={[
          [ts1, richStats],
          [ts2, noopStats],
        ]}
        onSelectDetail={onSelectDetail}
      />
    );

    expect(screen.getByTestId('batch-mobile-card-0')).toBeInTheDocument();
    expect(screen.getByTestId('batch-mobile-card-1')).toBeInTheDocument();

    expect(screen.getByText('+3 新增')).toBeInTheDocument();
    expect(screen.getByText('~1 改写')).toBeInTheDocument();
    expect(screen.getByText('-2 删除')).toBeInTheDocument();
    expect(screen.getByText('整目录×1')).toBeInTheDocument();
    expect(screen.getByText('元数据 +2')).toBeInTheDocument();
    expect(screen.getByText('GC 4')).toBeInTheDocument();
    expect(screen.getByText('同名保护×1')).toBeInTheDocument();
    expect(screen.getByText('超大跳过 2')).toBeInTheDocument();
    expect(screen.getByText('异常 1')).toBeInTheDocument();
    expect(screen.getByText('演练')).toBeInTheDocument();
    expect(screen.getByText('Movies/Dune (2024).strm')).toBeInTheDocument();
    expect(screen.getByText('等 6 项')).toBeInTheDocument();
    expect(screen.getByText('2.35 s')).toBeInTheDocument();

    expect(screen.getByText('无变更')).toBeInTheDocument();
    expect(screen.getByText('420 ms')).toBeInTheDocument();

    // Clicking task name button invokes onSelectDetail once via stopPropagation
    await user.click(screen.getByRole('button', { name: 'Movies Sync' }));
    expect(onSelectDetail).toHaveBeenCalledTimes(1);
    expect(onSelectDetail).toHaveBeenLastCalledWith({ ts: ts1, st: richStats });

    // Clicking detail button invokes onSelectDetail once via stopPropagation
    await user.click(screen.getByRole('button', { name: /查看 Shows Sync .* 执行明细/ }));
    expect(onSelectDetail).toHaveBeenCalledTimes(2);
    expect(onSelectDetail).toHaveBeenLastCalledWith({ ts: ts2, st: noopStats });

    // Clicking card container invokes onSelectDetail directly
    await user.click(screen.getByTestId('batch-mobile-card-0'));
    expect(onSelectDetail).toHaveBeenCalledTimes(3);
    expect(onSelectDetail).toHaveBeenLastCalledWith({ ts: ts1, st: richStats });

    // Keyboard activation on detail button works
    const firstDetailBtn = screen.getByRole('button', { name: /查看 Movies Sync .* 执行明细/ });
    firstDetailBtn.focus();
    await user.keyboard('{Enter}');
    expect(onSelectDetail).toHaveBeenCalledTimes(4);

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });
});
