import { describe, expect, it } from 'vitest';
import type { ActiveJob } from '../../../types/common';
import { makeDrive } from '../../../test/fixtures';
import {
  countUniqueActiveDriveJobs,
  formatDriveJobPhaseText,
  formatDriveJobProgressCount,
  getDriveJobProgressPercent,
  getDriveJobStatusBadge,
  getUnmatchedPendingJobs,
} from './driveJobBannerHelpers';

function makeJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'tree_pull',
    target_id: 'drv-1',
    target_name: 'Movies Drive',
    action_label: '全量拉取目录树',
    phase: '拉取目录节点中',
    processed: 500,
    total: 1000,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 10,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

describe('driveJobBannerHelpers', () => {
  it('deduplicates active and pending target IDs when counting unique jobs', () => {
    const jobs = [makeJob({ target_id: 'drv-1' }), makeJob({ id: 'job-2', target_id: 'drv-2' })];
    const pending = {
      'drv-1': { label: '全量拉取目录树', startedAt: 100 },
      'drv-3': { label: '增量同步', startedAt: 200 },
    };
    expect(countUniqueActiveDriveJobs(jobs, pending)).toBe(3);
  });

  it('calculates progress percent with SQLite 99% and standard 98% clamps', () => {
    expect(getDriveJobProgressPercent(makeJob({ total: 0 }))).toBeNull();
    expect(getDriveJobProgressPercent(makeJob({ total: undefined }))).toBeNull();
    expect(
      getDriveJobProgressPercent(makeJob({ processed: 10, total: 1000, phase: '写入 SQLite 快照' }))
    ).toBe(99);
    expect(getDriveJobProgressPercent(makeJob({ processed: 1200, total: 1000 }))).toBe(98);
    expect(getDriveJobProgressPercent(makeJob({ processed: 250, total: 1000 }))).toBe(25);
  });

  it('derives status badges, phase text, and formatted progress counts', () => {
    expect(getDriveJobStatusBadge(makeJob({ state: 'running' }))).toEqual({
      label: '全量拉取目录树',
      isPaused: false,
      isCancelling: false,
    });
    expect(getDriveJobStatusBadge(makeJob({ state: 'paused' }))).toEqual({
      label: '已暂停',
      isPaused: true,
      isCancelling: false,
    });
    expect(getDriveJobStatusBadge(makeJob({ state: 'cancelling' }))).toEqual({
      label: '停止中',
      isPaused: false,
      isCancelling: true,
    });

    expect(formatDriveJobPhaseText(makeJob({ state: 'paused', phase: '等待恢复' }))).toBe(
      '已暂停 · 等待恢复'
    );
    expect(formatDriveJobPhaseText(makeJob({ state: 'running', phase: '扫描中' }))).toBe('扫描中');

    expect(formatDriveJobProgressCount(makeJob({ processed: 1200, total: 2500 }))).toBe(
      '1,200 / 预估 2,500'
    );
    expect(formatDriveJobProgressCount(makeJob({ total: 0 }))).toBeNull();
  });

  it('filters pending jobs already present in active map and resolves drive names', () => {
    const activeJob = makeJob({ target_id: 'drv-1' });
    const driveJobById = new Map<string, ActiveJob>([['drv-1', activeJob]]);
    const pending = {
      'drv-1': { label: '全量拉取目录树', startedAt: 100 },
      'drv-2': { label: '增量同步', startedAt: 200 },
      'drv-missing': { label: '扫描', startedAt: 300 },
    };
    const drives = [makeDrive({ drive_id: 'drv-2', drive_name: 'Docs Drive' })];

    expect(getUnmatchedPendingJobs(pending, driveJobById, drives)).toEqual([
      { driveId: 'drv-2', driveName: 'Docs Drive', label: '增量同步' },
      { driveId: 'drv-missing', driveName: 'drv-missing', label: '扫描' },
    ]);
  });
});
