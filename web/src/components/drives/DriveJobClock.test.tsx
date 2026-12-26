import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../types/common';
import { DriveJobClock } from './DriveJobClock';

function makeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'tree_pull',
    target_id: 'drv-1',
    target_name: 'Media Drive',
    action_label: '全量拉取目录树',
    phase: '拉取目录节点中',
    processed: 120,
    total: 500,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 10,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

describe('DriveJobClock', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('renders elapsed time without speed by default and applies className', () => {
    const now = Date.now();
    render(
      <DriveJobClock
        job={makeJob({ elapsed_seconds: 65, processed: 130 })}
        fetchedAt={now}
        className="font-mono text-xs"
      />
    );

    const elapsed = screen.getByText('01:05');
    expect(elapsed).toHaveClass('font-mono', 'text-xs');
    expect(screen.queryByText(/节点\/秒/)).not.toBeInTheDocument();
  });

  it('renders node speed for tree_pull and item speed for drive_dedupe when showSpeed is enabled', () => {
    const now = Date.now();
    const { rerender } = render(
      <DriveJobClock
        job={makeJob({ kind: 'tree_pull', elapsed_seconds: 10, processed: 250 })}
        fetchedAt={now}
        showSpeed
      />
    );

    expect(screen.getByText('25 节点/秒')).toBeInTheDocument();
    expect(screen.getByText('00:10')).toBeInTheDocument();

    rerender(
      <DriveJobClock
        job={makeJob({ kind: 'drive_dedupe', elapsed_seconds: 5, processed: 40 })}
        fetchedAt={now}
        showSpeed
      />
    );

    expect(screen.getByText('8 项/秒')).toBeInTheDocument();
    expect(screen.getByText('00:05')).toBeInTheDocument();
  });

  it('hides speed when paused, elapsedSec < 2, or processed is 0', () => {
    const now = Date.now();
    const { rerender } = render(
      <DriveJobClock
        job={makeJob({ state: 'paused', elapsed_seconds: 20, processed: 100 })}
        fetchedAt={now}
        showSpeed
      />
    );
    expect(screen.queryByText(/节点\/秒/)).not.toBeInTheDocument();
    expect(screen.getByText('00:20')).toBeInTheDocument();

    rerender(
      <DriveJobClock
        job={makeJob({ state: 'running', elapsed_seconds: 1, processed: 100 })}
        fetchedAt={now}
        showSpeed
      />
    );
    expect(screen.queryByText(/节点\/秒/)).not.toBeInTheDocument();
    expect(screen.getByText('00:01')).toBeInTheDocument();

    rerender(
      <DriveJobClock
        job={makeJob({ state: 'running', elapsed_seconds: 10, processed: 0 })}
        fetchedAt={now}
        showSpeed
      />
    );
    expect(screen.queryByText(/节点\/秒/)).not.toBeInTheDocument();
  });

  it('ticks elapsed time forward for running jobs and stays frozen when paused', () => {
    vi.useFakeTimers();
    const fetchedAt = Date.now();
    const { rerender } = render(
      <DriveJobClock
        job={makeJob({ state: 'running', elapsed_seconds: 1, processed: 40 })}
        fetchedAt={fetchedAt}
        showSpeed
      />
    );

    expect(screen.getByText('00:01')).toBeInTheDocument();
    expect(screen.queryByText(/节点\/秒/)).not.toBeInTheDocument();

    act(() => {
      vi.advanceTimersByTime(3000);
    });

    expect(screen.getByText('00:04')).toBeInTheDocument();
    expect(screen.getByText('10 节点/秒')).toBeInTheDocument();

    rerender(
      <DriveJobClock
        job={makeJob({ state: 'paused', elapsed_seconds: 4, processed: 40 })}
        fetchedAt={Date.now()}
        showSpeed
      />
    );

    act(() => {
      vi.advanceTimersByTime(3000);
    });

    expect(screen.getByText('00:04')).toBeInTheDocument();
    expect(screen.queryByText(/节点\/秒/)).not.toBeInTheDocument();
  });
});
