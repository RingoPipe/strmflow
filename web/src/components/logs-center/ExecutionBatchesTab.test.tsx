import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import axe from 'axe-core';
import { describe, expect, it, vi } from 'vitest';
import type { SyncExecutionStats } from '../../types/tasks';
import { ExecutionBatchesTab } from './ExecutionBatchesTab';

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

function renderTab(overrides: Partial<React.ComponentProps<typeof ExecutionBatchesTab>> = {}) {
  const onTaskFilterChange = vi.fn();
  const onModeFilterChange = vi.fn();
  const onOnlyEffectiveChange = vi.fn();
  const onSelectDetail = vi.fn();

  const view = render(
    <div>
      <button id="tab-batches" type="button">
        执行批次记录
      </button>
      <ExecutionBatchesTab
        panelId="panel-batches"
        labelledBy="tab-batches"
        historyCount={0}
        filteredHistory={[]}
        taskNames={['Movies Sync', 'Shows Sync']}
        taskFilter="ALL"
        modeFilter="ALL"
        onlyEffective={true}
        onTaskFilterChange={onTaskFilterChange}
        onModeFilterChange={onModeFilterChange}
        onOnlyEffectiveChange={onOnlyEffectiveChange}
        onSelectDetail={onSelectDetail}
        {...overrides}
      />
    </div>
  );

  return {
    ...view,
    onTaskFilterChange,
    onModeFilterChange,
    onOnlyEffectiveChange,
    onSelectDetail,
  };
}

describe('ExecutionBatchesTab', () => {
  it('renders empty state when there is no history at all', () => {
    renderTab({ historyCount: 0, filteredHistory: [], onlyEffective: true });
    expect(screen.getByText('暂无执行记录')).toBeInTheDocument();
  });

  it('renders filtered-empty hint when onlyEffective hides empty runs', () => {
    renderTab({ historyCount: 3, filteredHistory: [], onlyEffective: true });
    expect(
      screen.getByText('当前筛选条件下暂无有效变更（取消勾选“隐藏无变更空跑”可查看全部批次）')
    ).toBeInTheDocument();
  });

  it('fires filter callbacks when task, mode, or onlyEffective controls change', async () => {
    const user = userEvent.setup();
    const { onTaskFilterChange, onModeFilterChange, onOnlyEffectiveChange } = renderTab();

    await user.selectOptions(screen.getByLabelText('按任务筛选'), 'Shows Sync');
    expect(onTaskFilterChange).toHaveBeenCalledWith('Shows Sync');

    await user.selectOptions(screen.getByLabelText('按触发模式筛选'), 'full_tree');
    expect(onModeFilterChange).toHaveBeenCalledWith('full_tree');

    await user.click(screen.getByRole('checkbox', { name: /隐藏无变更空跑/ }));
    expect(onOnlyEffectiveChange).toHaveBeenCalledWith(false);
  });

  it('renders execution rows with all counter badges, cleaned preview, and invokes onSelectDetail', async () => {
    const user = userEvent.setup();
    const richStats = makeStats({
      task_name: 'Movies Sync',
      mode: 'full_tree',
      dry_run: true,
      strm_created: 3,
      strm_updated: 2,
      strm_deleted: 1,
      folders_fast_deleted: 2,
      meta_downloaded: 4,
      meta_deleted_or_gc: 5,
      meta_oversize_skipped: 3,
      duplicate_siblings_spared: 1,
      errors: ['disk full'],
      sample_actions: ['[+STRM] Movies/Dune (2024).strm'],
      duration_ms: 2500,
    });
    const noopStats = makeStats({
      task_name: 'Shows Sync',
      mode: 'ScheduledIncremental',
      duration_ms: 350,
    });

    const ts1 = '2026-01-02T10:20:30Z';
    const ts2 = '2026-01-02T09:00:00Z';

    const { container, onSelectDetail } = renderTab({
      historyCount: 2,
      filteredHistory: [
        [ts1, richStats],
        [ts2, noopStats],
      ],
      onlyEffective: false,
    });

    expect(screen.getByRole('tabpanel', { name: '执行批次记录' })).toHaveAttribute(
      'id',
      'panel-batches'
    );

    // Rich stats badges
    expect(screen.getByText('+3 新增')).toBeInTheDocument();
    expect(screen.getByText('~2 改写')).toBeInTheDocument();
    expect(screen.getByText('-1 删除')).toBeInTheDocument();
    expect(screen.getByText('整目录×2')).toBeInTheDocument();
    expect(screen.getByText('元数据 +4')).toBeInTheDocument();
    expect(screen.getByText('GC 5')).toBeInTheDocument();
    expect(screen.getByText('同名保护×1')).toBeInTheDocument();
    expect(screen.getByText('超大跳过 3')).toBeInTheDocument();
    expect(screen.getByText('异常 1')).toBeInTheDocument();
    expect(screen.getByText('演练')).toBeInTheDocument();

    // Cleaned preview and extra count (3 + 2 + 1 = 6 items)
    expect(screen.getByText('Movies/Dune (2024).strm')).toBeInTheDocument();
    expect(screen.getByText('等 6 项')).toBeInTheDocument();

    // No-op row shows 无变更 and '-'
    expect(screen.getByText('无变更')).toBeInTheDocument();
    expect(screen.getByText('-')).toBeInTheDocument();

    // Clicking task button triggers onSelectDetail once (stopPropagation prevents double call)
    await user.click(screen.getByRole('button', { name: 'Movies Sync' }));
    expect(onSelectDetail).toHaveBeenCalledTimes(1);
    expect(onSelectDetail).toHaveBeenLastCalledWith({ ts: ts1, st: richStats });

    // Clicking 明细 button with accessible aria-label triggers onSelectDetail once
    await user.click(screen.getByRole('button', { name: /查看 Shows Sync .* 执行明细/ }));
    expect(onSelectDetail).toHaveBeenCalledTimes(2);
    expect(onSelectDetail).toHaveBeenLastCalledWith({ ts: ts2, st: noopStats });

    // Clicking the table row itself triggers onSelectDetail
    const row = screen.getByText('无变更').closest('tr');
    expect(row).not.toBeNull();
    await user.click(row!);
    expect(onSelectDetail).toHaveBeenCalledTimes(3);
    expect(onSelectDetail).toHaveBeenLastCalledWith({ ts: ts2, st: noopStats });

    const results = await axe.run(container, {
      rules: { 'color-contrast': { enabled: false } },
    });
    expect(results.violations).toEqual([]);
  });

  it('renders custom extraModes in mode filter and switches to mobile card list on narrow viewports', async () => {
    const user = userEvent.setup();
    const origMatchMedia = window.matchMedia;
    window.matchMedia = vi.fn().mockImplementation((query: string) => ({
      matches: query.includes('max-width: 767px'),
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
      dispatchEvent: vi.fn(),
    }));

    try {
      const customStats = makeStats({
        task_name: 'Anime Sync',
        mode: 'CustomTriggerMode',
        strm_created: 1,
      });
      const ts = '2026-01-03T12:00:00Z';
      const { onModeFilterChange, onSelectDetail } = renderTab({
        historyCount: 1,
        filteredHistory: [[ts, customStats]],
        availableModes: ['CustomTriggerMode'],
        onlyEffective: false,
      });

      const modeSelect = screen.getByLabelText('按触发模式筛选');
      await user.selectOptions(modeSelect, 'CustomTriggerMode');
      expect(onModeFilterChange).toHaveBeenCalledWith('CustomTriggerMode');

      const mobileCard = screen.getByTestId('batch-mobile-card-0');
      expect(mobileCard).toBeInTheDocument();
      await user.click(mobileCard);
      expect(onSelectDetail).toHaveBeenCalledWith({ ts, st: customStats });
    } finally {
      window.matchMedia = origMatchMedia;
    }
  });

  it('pre-mounts a polite live region that stays silent initially and announces filtered counts and empty states without moving focus', () => {
    const entry1: [string, SyncExecutionStats] = [
      '2026-01-02T10:20:30Z',
      makeStats({ task_name: 'Movies Sync', strm_created: 2 }),
    ];
    const entry2: [string, SyncExecutionStats] = [
      '2026-01-02T09:00:00Z',
      makeStats({ task_name: 'Shows Sync', strm_created: 1 }),
    ];

    const { rerender } = renderTab({
      loading: true,
      historyCount: 0,
      filteredHistory: [],
      onlyEffective: true,
    });

    const liveRegion = screen
      .getAllByRole('status')
      .find((el) => el.getAttribute('aria-busy') !== 'true');
    expect(liveRegion).toBeDefined();
    expect(liveRegion).toHaveAttribute('aria-live', 'polite');
    expect(liveRegion).toHaveAttribute('aria-atomic', 'true');
    expect(liveRegion).toHaveTextContent('');

    rerender(
      <div>
        <button id="tab-batches" type="button">
          执行批次记录
        </button>
        <ExecutionBatchesTab
          panelId="panel-batches"
          labelledBy="tab-batches"
          loading={false}
          historyCount={2}
          filteredHistory={[entry1, entry2]}
          taskNames={['Movies Sync', 'Shows Sync']}
          taskFilter="ALL"
          modeFilter="ALL"
          onlyEffective={true}
          onTaskFilterChange={vi.fn()}
          onModeFilterChange={vi.fn()}
          onOnlyEffectiveChange={vi.fn()}
          onSelectDetail={vi.fn()}
        />
      </div>
    );
    expect(liveRegion).toHaveTextContent('');

    const taskSelect = screen.getByLabelText('按任务筛选');
    taskSelect.focus();
    expect(document.activeElement).toBe(taskSelect);

    rerender(
      <div>
        <button id="tab-batches" type="button">
          执行批次记录
        </button>
        <ExecutionBatchesTab
          panelId="panel-batches"
          labelledBy="tab-batches"
          loading={false}
          historyCount={2}
          filteredHistory={[entry1]}
          taskNames={['Movies Sync', 'Shows Sync']}
          taskFilter="Movies Sync"
          modeFilter="ALL"
          onlyEffective={true}
          onTaskFilterChange={vi.fn()}
          onModeFilterChange={vi.fn()}
          onOnlyEffectiveChange={vi.fn()}
          onSelectDetail={vi.fn()}
        />
      </div>
    );
    expect(liveRegion).toHaveTextContent('当前显示 1 条执行批次记录');
    expect(document.activeElement).toBe(taskSelect);

    rerender(
      <div>
        <button id="tab-batches" type="button">
          执行批次记录
        </button>
        <ExecutionBatchesTab
          panelId="panel-batches"
          labelledBy="tab-batches"
          loading={false}
          historyCount={2}
          filteredHistory={[]}
          taskNames={['Movies Sync', 'Shows Sync']}
          taskFilter="Shows Sync"
          modeFilter="ALL"
          onlyEffective={true}
          onTaskFilterChange={vi.fn()}
          onModeFilterChange={vi.fn()}
          onOnlyEffectiveChange={vi.fn()}
          onSelectDetail={vi.fn()}
        />
      </div>
    );
    expect(liveRegion).toHaveTextContent(
      '当前筛选条件下暂无有效变更（取消勾选“隐藏无变更空跑”可查看全部批次）'
    );
    expect(document.activeElement).toBe(taskSelect);
  });

  it('renders cleanly when optional errors array is omitted on execution stats', () => {
    const partialStats = makeStats({
      task_name: 'Legacy Sync',
      strm_created: 1,
      errors: undefined as unknown as string[],
      meta_oversize_skipped: undefined,
    });
    renderTab({
      historyCount: 1,
      filteredHistory: [['2026-01-02T10:20:30Z', partialStats]],
      onlyEffective: false,
    });

    expect(screen.getByText('+1 新增')).toBeInTheDocument();
    expect(screen.queryByText(/异常/)).not.toBeInTheDocument();
  });
});
