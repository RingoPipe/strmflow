import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { ExecutionModeBadge } from './ExecutionModeBadge';

describe('ExecutionModeBadge', () => {
  it.each([
    ['RealtimeWebhook', 'GD 实时推送'],
    ['ScheduledIncremental', '定时增量'],
    ['WebhookFallbackPoll', '兜底轮询'],
    ['ManualIncremental', '手动增量'],
    ['TaskIncremental', '任务增量'],
    ['QuickActionSyncAll', '快捷增量'],
    ['WorkflowIncremental', '工作流增量'],
    ['PreTreeSyncCatchup', '树同步前追平'],
    ['DedupeCatchup', '去重后追平'],
    ['incremental_api', '增量同步'],
    ['full_tree', '目录树全量'],
    ['full_local', '本地全量'],
    ['TreeRebuildReconcile', '重建目录树对齐'],
    ['delete_approved', '熔断放行'],
  ])(
    'renders localized label and monochrome MetaTag styling for mode %s',
    (mode, expectedLabel) => {
      render(<ExecutionModeBadge mode={mode} />);
      const badge = screen.getByText(expectedLabel);
      expect(badge).toBeInTheDocument();
      expect(badge).toHaveClass('border-border-default', 'text-ink-secondary');
      expect(screen.queryByText('演练')).not.toBeInTheDocument();
    }
  );

  it('falls back to raw mode text with default styling for unknown modes', () => {
    render(<ExecutionModeBadge mode="custom_trigger" />);
    const badge = screen.getByText('custom_trigger');
    expect(badge).toBeInTheDocument();
    expect(badge).toHaveClass('border-border-default', 'text-ink-secondary');
  });

  it('renders dry-run indicator badge when dryRun is true', () => {
    render(<ExecutionModeBadge mode="full_tree" dryRun />);
    expect(screen.getByText('目录树全量')).toBeInTheDocument();
    expect(screen.getByText('演练')).toBeInTheDocument();
  });

  it('handles prototype-key mode names safely without throwing', () => {
    const { rerender } = render(<ExecutionModeBadge mode="constructor" />);
    expect(screen.getByText('constructor')).toBeInTheDocument();

    rerender(<ExecutionModeBadge mode="toString" />);
    expect(screen.getByText('toString')).toBeInTheDocument();
  });
});
