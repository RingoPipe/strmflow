import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { ExecutionModeBadge } from './ExecutionModeBadge';

describe('ExecutionModeBadge', () => {
  it.each([
    ['RealtimeWebhook', 'GD 实时推送', 'text-emerald-700'],
    ['ScheduledIncremental', '定时增量', 'text-sky-700'],
    ['WebhookFallbackPoll', '兜底轮询', 'text-slate-600'],
    ['ManualIncremental', '手动增量', 'text-cyan-700'],
    ['TaskIncremental', '任务增量', 'text-cyan-700'],
    ['QuickActionSyncAll', '快捷增量', 'text-cyan-700'],
    ['WorkflowIncremental', '工作流增量', 'text-violet-700'],
    ['PreTreeSyncCatchup', '树同步前追平', 'text-teal-700'],
    ['DedupeCatchup', '去重后追平', 'text-teal-700'],
    ['incremental_api', '增量同步', 'text-sky-700'],
    ['full_tree', '目录树全量', 'text-blue-700'],
    ['full_local', '本地全量', 'text-indigo-700'],
    ['TreeRebuildReconcile', '重建目录树对齐', 'text-blue-700'],
    ['delete_approved', '熔断放行', 'text-amber-700'],
  ])('renders localized label and styling for mode %s', (mode, expectedLabel, expectedClass) => {
    render(<ExecutionModeBadge mode={mode} />);
    const badge = screen.getByText(expectedLabel);
    expect(badge).toBeInTheDocument();
    expect(badge).toHaveClass(expectedClass);
    expect(screen.queryByText('演练')).not.toBeInTheDocument();
  });

  it('falls back to raw mode text with default styling for unknown modes', () => {
    render(<ExecutionModeBadge mode="custom_trigger" />);
    const badge = screen.getByText('custom_trigger');
    expect(badge).toBeInTheDocument();
    expect(badge).toHaveClass('text-slate-600');
  });

  it('renders dry-run indicator badge when dryRun is true', () => {
    render(<ExecutionModeBadge mode="full_tree" dryRun />);
    expect(screen.getByText('目录树全量')).toBeInTheDocument();
    expect(screen.getByText('演练')).toBeInTheDocument();
  });
});
