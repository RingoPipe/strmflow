import { describe, expect, it } from 'vitest';
import type { ActiveJob } from '../../../types/common';
import { makeAccount, makeDrive, makePool } from '../../../test/fixtures';
import { buildCarrierLookupIndex } from '../../../utils/streamCalibration';
import {
  buildDriveRowViewModel,
  computeDriveJobProgress,
  formatCursorToken,
  formatPullConcurrencyLabel,
  getDriveTypeLabel,
  getWatchStatusLabel,
  resolveDriveCarrierMeta,
} from './driveListHelpers';

function makeActiveJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'tree_pull',
    target_id: 'drv-1',
    target_name: 'Media Team Drive',
    action_label: '全量拉取目录树',
    phase: '拉取目录节点中',
    processed: 50,
    total: 100,
    started_at: '2026-01-01T00:00:00Z',
    elapsed_seconds: 12,
    state: 'running',
    can_pause: true,
    can_cancel: true,
    ...overrides,
  };
}

describe('driveListHelpers', () => {
  it('formats drive type, watch status, and cursor tokens', () => {
    expect(getDriveTypeLabel(true)).toBe('共享盘');
    expect(getDriveTypeLabel(false)).toBe('个人盘');
    expect(getWatchStatusLabel(true)).toBe('Push监听');
    expect(getWatchStatusLabel(false)).toBe('轮询/手动');
    expect(formatCursorToken('12345')).toBe('#12345');
    expect(formatCursorToken('')).toBe('#-');
  });

  it('computes active job progress with clamping and SQLite write override', () => {
    expect(computeDriveJobProgress(undefined)).toEqual({ hasTotal: false, percent: null });
    expect(computeDriveJobProgress(makeActiveJob({ total: 0 }))).toEqual({
      hasTotal: false,
      percent: null,
    });
    expect(computeDriveJobProgress(makeActiveJob({ processed: 50, total: 100 }))).toEqual({
      hasTotal: true,
      percent: 50,
    });
    expect(computeDriveJobProgress(makeActiveJob({ processed: 120, total: 100 }))).toEqual({
      hasTotal: true,
      percent: 98,
    });
    expect(
      computeDriveJobProgress(
        makeActiveJob({ processed: 80, total: 100, phase: '正在写入 SQLite 索引' })
      )
    ).toEqual({
      hasTotal: true,
      percent: 99,
    });
  });

  it('formats pull concurrency labels across manual, pending-continue, locked, and auto modes', () => {
    expect(
      formatPullConcurrencyLabel(
        makeDrive({ pull_concurrency_mode: 'manual', pull_concurrency: 0 }),
        16
      )
    ).toBe('手动 1 流');
    expect(
      formatPullConcurrencyLabel(
        makeDrive({ pull_concurrency_mode: 'manual', pull_concurrency: 12 }),
        16
      )
    ).toBe('手动 12 流');
    expect(
      formatPullConcurrencyLabel(
        makeDrive({
          pull_concurrency_mode: 'auto',
          pull_concurrency: 8,
          pull_calibrated_at: '',
        }),
        16
      )
    ).toBe('已测 8 流（可续探）');
    expect(
      formatPullConcurrencyLabel(
        makeDrive({
          pull_concurrency_mode: 'auto',
          pull_concurrency: 16,
          pull_calibrated_at: '',
        }),
        16
      )
    ).toBe('锁定 16 流');
    expect(
      formatPullConcurrencyLabel(
        makeDrive({
          pull_concurrency_mode: 'auto',
          pull_concurrency: 8,
          pull_calibrated_at: '2026-01-01T00:00:00Z',
        }),
        16
      )
    ).toBe('锁定 8 流');
    expect(
      formatPullConcurrencyLabel(
        makeDrive({ pull_concurrency_mode: 'auto', pull_concurrency: 0 }),
        24
      )
    ).toBe('自动探顶 (上限 24 流)');
  });

  it('resolves pool carrier, single team drive carrier, personal drive, and dedicated watch account', () => {
    const acc1 = makeAccount({ id: 'acc-1', name: 'Primary OAuth' });
    const acc2 = makeAccount({
      id: 'acc-2',
      name: 'Watcher OAuth',
      client_id: 'client-2',
    });
    const sa1 = makeAccount({
      id: 'sa-1',
      name: 'SA 1',
      auth_type: 'service_account',
      sa_project_id: 'proj-a',
    });
    const sa2 = makeAccount({
      id: 'sa-2',
      name: 'SA 2',
      auth_type: 'service_account',
      sa_project_id: 'proj-b',
    });
    const pool = makePool({ id: 'pool-1', name: 'SA Pool 1', account_ids: ['sa-1', 'sa-2'] });

    const poolMeta = resolveDriveCarrierMeta(
      makeDrive({
        account_id: 'acc-1',
        watch_account_id: 'acc-2',
        pool_id: 'pool-1',
      }),
      [acc1, acc2, sa1, sa2],
      [pool]
    );
    expect(poolMeta.accountName).toBe('Primary OAuth');
    expect(poolMeta.watchAccountName).toBe('Watcher OAuth');
    expect(poolMeta.carrierBadge).toEqual({
      kind: 'pool',
      label: '载体：SA Pool 1（2号）· 自动探顶 (上限 16 流)',
      title: '读流载体：SA Pool 1（2 号 · 2 项目 · 推荐上限 16 流）',
    });

    const singleTeamMeta = resolveDriveCarrierMeta(
      makeDrive({
        drive_id: 'drv-team',
        account_id: 'acc-1',
        watch_account_id: 'acc-1',
        pool_id: '',
        is_team_drive: true,
        pull_stream_cap: 12,
      }),
      [acc1],
      []
    );
    expect(singleTeamMeta.watchAccountName).toBeNull();
    expect(singleTeamMeta.effectiveCap).toBe(12);
    expect(singleTeamMeta.carrierBadge).toEqual({
      kind: 'single',
      label: '单号载体 · 自动探顶 (上限 12 流)',
      title: '读流载体：单账号（推荐上限 16 流）',
    });

    const personalMeta = resolveDriveCarrierMeta(
      makeDrive({
        drive_id: 'root',
        account_id: 'missing-acc',
        pool_id: '',
        is_team_drive: false,
      }),
      [acc1],
      []
    );
    expect(personalMeta.accountName).toBe('missing-acc');
    expect(personalMeta.carrierBadge).toBeNull();
  });

  it('builds a complete DriveRowViewModel for active and pending jobs', () => {
    const drive = makeDrive({ drive_id: 'drv-1', watch_channel_id: 'ch-1' });
    const job = makeActiveJob({ target_id: 'drv-1', processed: 25, total: 100 });
    const jobsMap = new Map<string, ActiveJob>([['drv-1', job]]);

    const activeRow = buildDriveRowViewModel(drive, [makeAccount()], [], jobsMap, {});
    expect(activeRow.isBusy).toBe(true);
    expect(activeRow.hasWatch).toBe(true);
    expect(activeRow.busyLabel).toBe('全量拉取目录树');
    expect(activeRow.progress).toEqual({ hasTotal: true, percent: 25 });

    const pendingRow = buildDriveRowViewModel(drive, [makeAccount()], [], new Map(), {
      'drv-1': { label: '增量同步', startedAt: 1000 },
    });
    expect(pendingRow.isBusy).toBe(true);
    expect(pendingRow.busyLabel).toBe('增量同步');
    expect(pendingRow.progress).toEqual({ hasTotal: false, percent: null });

    const precomputed = resolveDriveCarrierMeta(drive, [makeAccount()], []);
    const reusedRow = buildDriveRowViewModel(drive, [], [], new Map(), {}, precomputed);
    expect(reusedRow.carrierMeta).toBe(precomputed);
  });

  it('matches unindexed resolveDriveCarrierMeta with CarrierLookupIndex across 200 drives', () => {
    const accounts = Array.from({ length: 500 }, (_, i) =>
      makeAccount({
        id: `acc-${i}`,
        name: `Account ${i}`,
        auth_type: i % 2 === 0 ? 'service_account' : 'oauth',
        sa_project_id: `proj-${i % 20}`,
      })
    );
    const pools = Array.from({ length: 50 }, (_, p) =>
      makePool({
        id: `pool-${p}`,
        name: `Pool ${p}`,
        account_ids: Array.from({ length: 30 }, (_, m) => `acc-${(p * 10 + m) % 500}`),
      })
    );
    const drives = Array.from({ length: 200 }, (_, d) =>
      makeDrive({
        drive_id: `drv-${d}`,
        account_id: `acc-${d % 500}`,
        watch_account_id: d % 4 === 0 ? `acc-${(d + 1) % 500}` : '',
        pool_id: d % 3 === 0 ? '' : `pool-${d % 50}`,
        is_team_drive: d % 5 !== 0,
      })
    );

    const t0Unindexed = performance.now();
    const unindexed = drives.map((d) => resolveDriveCarrierMeta(d, accounts, pools));
    const unindexedMs = performance.now() - t0Unindexed;

    const t0Indexed = performance.now();
    const index = buildCarrierLookupIndex(pools, accounts);
    const indexed = drives.map((d) => resolveDriveCarrierMeta(d, accounts, pools, index));
    const indexedMs = performance.now() - t0Indexed;

    expect(indexed).toEqual(unindexed);
    expect(indexedMs).toBeLessThan(unindexedMs);
  });
});
