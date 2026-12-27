import { describe, expect, it } from 'vitest';
import type { SyncExecutionStats } from '../../../types/tasks';
import { buildActivityBuckets, extractHistoryFilterOptions } from './executionRecordsHelpers';

function makeStats(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Movies Sync',
    mode: 'RealtimeWebhook',
    dry_run: false,
    duration_ms: 500,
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

describe('executionRecordsHelpers', () => {
  it('extracts unique non-empty task names and modes in order', () => {
    const history: [string, SyncExecutionStats][] = [
      ['2026-01-02T12:00:00Z', makeStats({ task_name: 'Movies', mode: 'full_tree' })],
      ['2026-01-02T11:00:00Z', makeStats({ task_name: 'Movies', mode: '' })],
      ['2026-01-02T10:00:00Z', makeStats({ task_name: 'Shows', mode: 'RealtimeWebhook' })],
    ];

    expect(extractHistoryFilterOptions(history)).toEqual({
      taskNames: ['Movies', 'Shows'],
      availableModes: ['full_tree', 'RealtimeWebhook'],
    });
  });

  it('pads recent activity buckets and flags entries with errors', () => {
    const history: [string, SyncExecutionStats][] = [
      ['2026-01-02T12:00:00Z', makeStats({ strm_created: 2, strm_updated: 1, errors: ['boom'] })],
      [
        '2026-01-02T11:00:00Z',
        makeStats({ strm_deleted: 3, errors: undefined as unknown as string[] }),
      ],
    ];

    const buckets = buildActivityBuckets(history, 4);
    expect(buckets).toEqual([
      { count: 0, hasError: false },
      { count: 0, hasError: false },
      { count: 3, hasError: false },
      { count: 4, hasError: true },
    ]);
  });

  it('guards buildActivityBuckets against non-finite/non-positive slots and non-finite counters', () => {
    const history: [string, SyncExecutionStats][] = [
      [
        '2026-01-02T12:00:00Z',
        makeStats({
          strm_created: Number.NaN,
          strm_updated: Number.POSITIVE_INFINITY,
          strm_deleted: -3,
          errors: ['err'],
        }),
      ],
    ];

    expect(buildActivityBuckets(history, 0)).toEqual([]);
    expect(buildActivityBuckets(history, -4)).toEqual([]);
    expect(buildActivityBuckets(history, Number.NaN)).toEqual([]);
    expect(buildActivityBuckets(history, Number.POSITIVE_INFINITY)).toEqual([]);
    expect(buildActivityBuckets(history, 2.9)).toEqual([
      { count: 0, hasError: false },
      { count: 1, hasError: true },
    ]);
  });
});
