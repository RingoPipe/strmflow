import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import type { ActiveJob } from '../../types/common';
import { createDefaultOpenListConfig } from '../../types/drives';
import { DriveJobClock } from './DriveJobClock';
import {
  buildChildCloudPath,
  clampOpenListQps,
  DEFAULT_DEDUPE_OPTS,
  formatBytes,
  formatElapsed,
  formatEpoch,
  jobElapsedSec,
  sanitizeOpenListConfig,
  toSafeNonNegativeInt,
  validateOpenListHost,
} from './driveHelpers';

function makeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'tree_pull',
    target_id: 'drv-1',
    target_name: 'Media Drive',
    action_label: '全量拉取目录树',
    phase: '拉取目录节点中',
    processed: 600,
    total: 1000,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 10,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

describe('driveHelpers', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('formats bytes with fixed 2-decimal precision for MB+ and re-exports time helpers', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(1024)).toBe('1 KB');
    expect(formatBytes(1024 * 1024 * 2.5)).toBe('2.50 MB');
    expect(formatBytes(1024 ** 3 * 1.25)).toBe('1.25 GB');

    expect(formatElapsed(0)).toBe('00:00');
    expect(formatElapsed(65)).toBe('01:05');
    expect(formatEpoch(0)).toBe('-');
    expect(formatEpoch(1700000000)).not.toBe('-');

    const job = makeJob({ elapsed_seconds: 12, state: 'running' });
    const fetchedAt = 10_000;
    expect(jobElapsedSec(job, 15_000, fetchedAt)).toBe(17);
    expect(jobElapsedSec({ ...job, state: 'paused' }, 15_000, fetchedAt)).toBe(12);
  });

  it('exposes safe dry-run defaults in DEFAULT_DEDUPE_OPTS', () => {
    expect(DEFAULT_DEDUPE_OPTS).toEqual({
      dry_run: true,
      path_prefix: '',
      merge_duplicate_dirs: true,
      dedupe_identical_files: true,
      size_mismatch_policy: 'smart_by_type',
      clean_zero_byte_files: true,
      clean_empty_dirs: true,
      write_pool_id: '',
      concurrency: 0,
    });
  });

  it('renders DriveJobClock elapsed time, live ticks, and speed unit by job kind', () => {
    vi.useFakeTimers();
    const now = new Date('2026-01-01T00:00:10Z').getTime();
    vi.setSystemTime(now);

    const { rerender } = render(
      <DriveJobClock
        job={makeJob({ kind: 'tree_pull', processed: 600, elapsed_seconds: 10 })}
        fetchedAt={now}
        showSpeed
        className="custom-clock"
      />
    );

    expect(screen.getByText('60 节点/秒')).toBeInTheDocument();
    const elapsedEl = screen.getByText('00:10');
    expect(elapsedEl).toHaveClass('custom-clock');

    act(() => {
      vi.advanceTimersByTime(2000);
    });
    expect(screen.getByText('00:12')).toBeInTheDocument();
    expect(screen.getByText('50 节点/秒')).toBeInTheDocument();

    rerender(
      <DriveJobClock
        job={makeJob({ kind: 'drive_dedupe', processed: 120, elapsed_seconds: 10 })}
        fetchedAt={now}
        showSpeed
      />
    );
    expect(screen.getByText('10 项/秒')).toBeInTheDocument();
  });

  it('hides speed when disabled, paused, unprocessed, or elapsed < 2s', () => {
    const now = Date.now();

    const { rerender } = render(
      <DriveJobClock
        job={makeJob({ processed: 500, elapsed_seconds: 10 })}
        fetchedAt={now}
        showSpeed={false}
      />
    );
    expect(screen.queryByText(/\/秒/)).not.toBeInTheDocument();

    rerender(
      <DriveJobClock
        job={makeJob({ state: 'paused', processed: 500, elapsed_seconds: 10 })}
        fetchedAt={now}
        showSpeed
      />
    );
    expect(screen.queryByText(/\/秒/)).not.toBeInTheDocument();

    rerender(
      <DriveJobClock
        job={makeJob({ processed: 0, elapsed_seconds: 10 })}
        fetchedAt={now}
        showSpeed
      />
    );
    expect(screen.queryByText(/\/秒/)).not.toBeInTheDocument();

    rerender(
      <DriveJobClock
        job={makeJob({ processed: 50, elapsed_seconds: 1 })}
        fetchedAt={now}
        showSpeed
      />
    );
    expect(screen.queryByText(/\/秒/)).not.toBeInTheDocument();
  });

  it('guards formatBytes against negative or non-finite numbers and normalizes counts and OpenList config', () => {
    expect(formatBytes(-100)).toBe('0 B');
    expect(formatBytes(Number.NaN)).toBe('0 B');
    expect(formatBytes(Number.POSITIVE_INFINITY)).toBe('0 B');

    expect(toSafeNonNegativeInt(12.9)).toBe(12);
    expect(toSafeNonNegativeInt(-5)).toBe(0);
    expect(toSafeNonNegativeInt(Number.NaN, 7)).toBe(7);

    expect(clampOpenListQps(0)).toBe(0.1);
    expect(clampOpenListQps(50)).toBe(20);
    expect(clampOpenListQps(Number.NaN)).toBe(1);
    expect(clampOpenListQps(3.5)).toBe(3.5);

    expect(validateOpenListHost('')).toBe('请填写 OpenList 服务地址');
    expect(validateOpenListHost('ftp://example.com')).toContain('http://');
    expect(validateOpenListHost('http://')).toContain('http://');
    expect(validateOpenListHost('https://alist.example.com:5244/')).toBeUndefined();

    const baseConfig = createDefaultOpenListConfig();
    expect(
      sanitizeOpenListConfig({
        ...baseConfig,
        host: '  https://alist.example.com  ',
        token: '  tok  ',
        root_path: '  ',
        password: 'pw',
        qps_limit: 99,
        prune_unchanged_dirs: true,
        force_refresh: false,
      })
    ).toEqual({
      ...baseConfig,
      host: 'https://alist.example.com',
      token: '  tok  ',
      root_path: '/',
      password: 'pw',
      qps_limit: 20,
      prune_unchanged_dirs: true,
      force_refresh: false,
    });

    expect(buildChildCloudPath('/', 'Movies')).toBe('/Movies');
    expect(buildChildCloudPath('/Media/', '/Movies')).toBe('/Media/Movies');
    expect(buildChildCloudPath('/Media', '4K')).toBe('/Media/4K');
  });
});
