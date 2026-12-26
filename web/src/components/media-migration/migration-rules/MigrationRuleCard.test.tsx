import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { MediaMigrationRule } from '../../../types/mediaCatalog';
import { MigrationRuleCard } from './MigrationRuleCard';

const AUTO_RULE: MediaMigrationRule = {
  id: 'rule-auto',
  name: '自动归档规则',
  enabled: false,
  src_task_id: 'unknown-src',
  dst_task_id: 't2',
  dst_subpath: '2026',
  granularity: 'series',
  completion_scope: 'series_ended',
  version_policy: 'preferred_groups',
  preferred_groups: ['LoliHouse'],
  quiet_days: 7,
  conflict_policy: 'skip_existing',
  refresh_emby: true,
  refresh_rclone: true,
  execution_mode: 'auto',
  cron_expr: '',
  last_run_at: null,
  last_summary: '',
};

describe('MigrationRuleCard', () => {
  it('renders auto mode, fallback task id, dst subpath, busy state, and fires action callbacks', () => {
    const onToggleEnabled = vi.fn();
    const onDryRun = vi.fn();
    const onRunNow = vi.fn();
    const onEdit = vi.fn();
    const onDelete = vi.fn();

    const { rerender } = render(
      <MigrationRuleCard
        rule={AUTO_RULE}
        taskNameById={new Map([['t2', '完结动漫']])}
        busy={true}
        onToggleEnabled={onToggleEnabled}
        onDryRun={onDryRun}
        onRunNow={onRunNow}
        onEdit={onEdit}
        onDelete={onDelete}
      />
    );

    expect(screen.getByText('直接自动迁移')).toBeInTheDocument();
    expect(screen.getByText('unknown-src → 完结动漫 / 2026')).toBeInTheDocument();
    expect(screen.queryByText(/整体元数据/)).not.toBeInTheDocument();
    expect(screen.getByText('模拟演练').closest('button')).toBeDisabled();
    expect(screen.getByText('立即执行').closest('button')).toBeDisabled();

    rerender(
      <MigrationRuleCard
        rule={AUTO_RULE}
        taskNameById={new Map([['t2', '完结动漫']])}
        busy={false}
        onToggleEnabled={onToggleEnabled}
        onDryRun={onDryRun}
        onRunNow={onRunNow}
        onEdit={onEdit}
        onDelete={onDelete}
      />
    );

    fireEvent.click(screen.getByLabelText('启用'));
    fireEvent.click(screen.getByText('模拟演练'));
    fireEvent.click(screen.getByText('立即执行'));
    fireEvent.click(screen.getByText('编辑'));
    fireEvent.click(screen.getByText('删除'));

    expect(onToggleEnabled).toHaveBeenCalledWith(AUTO_RULE);
    expect(onDryRun).toHaveBeenCalledWith(AUTO_RULE);
    expect(onRunNow).toHaveBeenCalledWith(AUTO_RULE);
    expect(onEdit).toHaveBeenCalledWith(AUTO_RULE);
    expect(onDelete).toHaveBeenCalledWith(AUTO_RULE);
  });

  it('renders approval badge, fallback dst task id, shared meta mode, cron, and last summary', () => {
    const approvalRule: MediaMigrationRule = {
      ...AUTO_RULE,
      id: 'rule-approval',
      name: '单季待办规则',
      enabled: true,
      src_task_id: 't1',
      dst_task_id: 'unknown-dst',
      dst_subpath: '',
      granularity: 'season',
      shared_meta_mode: 'skip',
      execution_mode: 'approval',
      cron_expr: '0 4 * * *',
      last_summary: '上次命中 3 项',
    };

    render(
      <MigrationRuleCard
        rule={approvalRule}
        taskNameById={new Map([['t1', '追新动漫']])}
        busy={false}
        onToggleEnabled={vi.fn()}
        onDryRun={vi.fn()}
        onRunNow={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
      />
    );

    expect(screen.getByText('生成待办审批')).toBeInTheDocument();
    expect(screen.getByText('追新动漫 → unknown-dst')).toBeInTheDocument();
    expect(screen.getByText('整体元数据：不同步（Emby 自刷）')).toBeInTheDocument();
    expect(screen.getByText('0 4 * * *')).toBeInTheDocument();
    expect(screen.getByText('最近执行：上次命中 3 项')).toBeInTheDocument();
  });

  it('disables controls appropriately while live-running, toggling, or deleting', () => {
    const { rerender } = render(
      <MigrationRuleCard
        rule={AUTO_RULE}
        taskNameById={new Map([['t2', '完结动漫']])}
        busy={true}
        runningMode="live"
        toggling={true}
        deleting={false}
        onToggleEnabled={vi.fn()}
        onDryRun={vi.fn()}
        onRunNow={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
      />
    );

    expect(screen.getByLabelText('启用')).toBeDisabled();
    expect(screen.getByRole('button', { name: '立即执行' })).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByRole('button', { name: '模拟演练' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '删除' })).toBeDisabled();

    rerender(
      <MigrationRuleCard
        rule={AUTO_RULE}
        taskNameById={new Map([['t2', '完结动漫']])}
        busy={false}
        runningMode={null}
        toggling={false}
        deleting={true}
        onToggleEnabled={vi.fn()}
        onDryRun={vi.fn()}
        onRunNow={vi.fn()}
        onEdit={vi.fn()}
        onDelete={vi.fn()}
      />
    );

    expect(screen.getByRole('button', { name: '删除' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '删除' })).toHaveAttribute('aria-busy', 'true');
    expect(screen.getByRole('button', { name: '编辑' })).toBeDisabled();
    expect(screen.getByRole('button', { name: '模拟演练' })).toBeDisabled();
  });
});
