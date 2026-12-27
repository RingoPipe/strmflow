import { describe, expect, it } from 'vitest';
import type { DashboardMediaResp, MediaActivityRecord } from '../../types/dashboard';
import type { SyncExecutionStats } from '../../types/tasks';
import type { DisplayLogEvent } from '../../stores/sseLogStore';
import {
  EXECUTION_MODE_BADGE_MAP,
  EXECUTION_MODE_FILTER_OPTIONS,
  buildLogExportFilename,
  cleanActionPreview,
  collectActiveLogScopes,
  computeExecutionSummary,
  filterExecutionHistory,
  filterLiveLogs,
  filterMediaActivities,
  formatPlainLogLine,
  getExecutionModeLabel,
  hasEffectiveChanges,
  logLevelBadgeClass,
} from './logsCenterHelpers';

function makeStats(overrides: Partial<SyncExecutionStats> = {}): SyncExecutionStats {
  return {
    task_id: 'task-1',
    task_name: 'Movies',
    mode: 'RealtimeWebhook',
    dry_run: false,
    duration_ms: 120,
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

function makeLog(overrides: Partial<DisplayLogEvent> = {}): DisplayLogEvent {
  return {
    id: 1,
    timestamp: '2026-01-01T12:00:00Z',
    formattedTime: '12:00:00',
    level: 'INFO',
    scope: 'sync',
    message: 'hello',
    ...overrides,
  };
}

function makeMediaRecord(overrides: Partial<MediaActivityRecord> = {}): MediaActivityRecord {
  return {
    id: 1,
    created_at: '2026-01-01T12:00:00Z',
    task_id: 't1',
    task_name: 'Shows',
    action: 'added',
    media_title: 'Andor',
    episode_label: 'S01E01',
    file_name: 'Andor.S01E01.mkv',
    rel_path: 'Shows/Andor/S01E01.strm',
    file_size: 1024,
    meta_gc_count: 0,
    poster_url: '',
    emby_web_url: '',
    ...overrides,
  };
}

describe('logsCenterHelpers', () => {
  it('detects effective execution changes across all counters, flags, and errors', () => {
    expect(hasEffectiveChanges(makeStats())).toBe(false);
    expect(hasEffectiveChanges(makeStats({ errors: undefined as unknown as string[] }))).toBe(
      false
    );
    expect(hasEffectiveChanges(makeStats({ strm_created: 1 }))).toBe(true);
    expect(hasEffectiveChanges(makeStats({ meta_oversize_skipped: 2 }))).toBe(true);
    expect(hasEffectiveChanges(makeStats({ circuit_breaker_triggered: true }))).toBe(true);
    expect(hasEffectiveChanges(makeStats({ errors: ['boom'] }))).toBe(true);
  });

  it('cleans action preview prefixes and formats plain log lines', () => {
    expect(cleanActionPreview('[+STRM] Movies/Dune.strm')).toBe('Movies/Dune.strm');
    expect(cleanActionPreview('[-目录] Shows/Old')).toBe('Shows/Old');
    expect(cleanActionPreview('[同名保护] Movies/Dup.strm')).toBe('Movies/Dup.strm');
    expect(formatPlainLogLine(makeLog({ level: 'WARN', scope: 'gd', message: 'retrying' }))).toBe(
      '12:00:00 [WARN] [gd] retrying'
    );
  });

  it('maps log level badge classes with standard Tailwind v3 opacity modifiers and builds export filenames', () => {
    const cases: [string, string, string][] = [
      ['error', 'bg-rose-500/10', 'dark:bg-rose-400/15'],
      ['WARN', 'bg-amber-500/15', 'dark:bg-amber-400/15'],
      ['WARNING', 'bg-amber-500/15', 'dark:bg-amber-400/15'],
      ['SUCCESS', 'bg-emerald-500/10', 'dark:bg-emerald-400/15'],
      ['DEBUG', 'bg-slate-500/10', 'dark:bg-zinc-400/15'],
      ['TRACE', 'bg-slate-400/10', 'dark:bg-zinc-500/15'],
      ['INFO', 'bg-teal-500/10', 'dark:bg-teal-400/15'],
    ];

    for (const [level, lightBg, darkBg] of cases) {
      const cls = logLevelBadgeClass(level);
      expect(cls).toContain(lightBg);
      expect(cls).toContain(darkBg);
      expect(cls).not.toMatch(/\/(?:12|14)\b/);
    }

    expect(buildLogExportFilename(new Date(2026, 0, 2, 3, 4, 5))).toBe(
      'strmflow-logs-20260102-030405.log'
    );
  });

  it('filters live logs by level, keyword, and sort order', () => {
    const logs = [
      makeLog({ id: 1, level: 'INFO', scope: 'gd_webhook', message: 'first' }),
      makeLog({ id: 2, level: 'ERROR', scope: 'strm_sync', message: 'failed' }),
      makeLog({ id: 3, level: 'WARNING', scope: 'gd_webhook', message: 'retrying' }),
      makeLog({ id: 4, level: 'DEBUG', scope: 'gd_webhook', message: 'trace detail' }),
    ];

    expect(filterLiveLogs(logs, 'ALL', '', true).map((l) => l.id)).toEqual([4, 3, 2, 1]);
    expect(filterLiveLogs(logs, 'ERROR', 'strm', false).map((l) => l.id)).toEqual([2]);
    expect(filterLiveLogs(logs, 'WARN', '', false).map((l) => l.id)).toEqual([3]);
    expect(filterLiveLogs(logs, 'DEBUG', '', false).map((l) => l.id)).toEqual([4]);
    expect(filterLiveLogs(logs, 'ALL', '', false, 'strm_sync').map((l) => l.id)).toEqual([2]);
    expect(collectActiveLogScopes(logs)).toEqual([
      { scope: 'gd_webhook', count: 3 },
      { scope: 'strm_sync', count: 1 },
    ]);
  });

  it('filters execution history and computes execution summary totals', () => {
    const history: [string, SyncExecutionStats][] = [
      ['2026-01-01T00:00:00Z', makeStats({ task_name: 'A', mode: 'full_tree', strm_created: 3 })],
      ['2026-01-01T01:00:00Z', makeStats({ task_name: 'B', mode: 'full_local' })],
      [
        '2026-01-01T02:00:00Z',
        makeStats({
          task_name: 'A',
          mode: 'RealtimeWebhook',
          strm_updated: 2,
          strm_deleted: 1,
          meta_deleted_or_gc: 4,
        }),
      ],
    ];

    const effective = history.filter(([, st]) => hasEffectiveChanges(st));
    expect(computeExecutionSummary(history, effective)).toEqual({
      effectiveCount: 2,
      hiddenEmptyCount: 1,
      created: 3,
      updated: 2,
      deleted: 1,
      gc: 4,
    });

    expect(filterExecutionHistory(history, true, 'A', 'ALL')).toHaveLength(2);
    expect(filterExecutionHistory(history, false, 'ALL', 'full_local')).toHaveLength(1);
  });

  it('merges, sorts descending by id, and filters media activities', () => {
    const media: DashboardMediaResp = {
      emby_connected: false,
      emby_summaries: [],
      latest_items: [],
      recent_added: [makeMediaRecord({ id: 10, action: 'added', media_title: 'Andor' })],
      recent_deleted: [makeMediaRecord({ id: 20, action: 'deleted', media_title: 'Severance' })],
      today_added_count: 1,
      today_deleted_count: 1,
    };

    expect(filterMediaActivities(media, 'ALL', '').map((r) => r.id)).toEqual([20, 10]);
    expect(filterMediaActivities(media, 'added', '').map((r) => r.id)).toEqual([10]);
    expect(filterMediaActivities(media, 'deleted', 'sev').map((r) => r.id)).toEqual([20]);
    expect(filterMediaActivities(media, 'ALL', '  severance  ').map((r) => r.id)).toEqual([20]);
    expect(filterMediaActivities(media, 'ALL', '   ').map((r) => r.id)).toEqual([20, 10]);
    expect(filterMediaActivities(media, 'ALL', 'nonexistent')).toEqual([]);
    expect(filterMediaActivities(null, 'ALL', '')).toEqual([]);
  });

  it('registers all FileManager trigger modes in badge map and filter options', () => {
    const modes = [
      'FileManagerSaveContent',
      'FileManagerRename',
      'FileManagerBatchRename',
      'FileManagerUpload',
      'FileManagerMkdir',
      'FileManagerDelete',
      'FileManagerMove',
      'FileManagerTransfer',
      'FileManagerMoveDelete',
    ];
    for (const mode of modes) {
      expect(EXECUTION_MODE_BADGE_MAP[mode]).toBeDefined();
      expect(getExecutionModeLabel(mode)).not.toBe(mode);
      expect(EXECUTION_MODE_FILTER_OPTIONS.some((opt) => opt.value === mode)).toBe(true);
    }
  });

  it('guards against invalid dates, prototype keys, non-finite counters, and nullish fields', () => {
    expect(buildLogExportFilename(new Date('invalid-date'))).toMatch(
      /^strmflow-logs-\d{8}-\d{6}\.log$/
    );
    expect(getExecutionModeLabel('constructor')).toBe('constructor');
    expect(getExecutionModeLabel('toString')).toBe('toString');
    expect(getExecutionModeLabel(undefined as unknown as string)).toBe('');
    expect(logLevelBadgeClass(undefined as unknown as string)).toContain('bg-teal-500/10');
    expect(
      formatPlainLogLine({
        id: 1,
        timestamp: '',
        formattedTime: undefined as unknown as string,
        level: undefined as unknown as string,
        scope: undefined as unknown as string,
        message: undefined as unknown as string,
      })
    ).toBe(' [] [] ');

    const logs = [
      makeLog({
        id: 1,
        level: undefined as unknown as string,
        scope: undefined as unknown as string,
        message: undefined as unknown as string,
      }),
      makeLog({ id: 2, level: 'warn', scope: 'sync', message: 'slow' }),
    ];
    expect(filterLiveLogs(logs, 'warn', 'sync', false).map((l) => l.id)).toEqual([2]);
    expect(filterLiveLogs(logs, '', undefined as unknown as string, false)).toHaveLength(2);
    expect(filterLiveLogs(logs, 'ALL', '', false, undefined as unknown as string)).toHaveLength(2);
    expect(filterLiveLogs(logs, 'ALL', '', false, 'sync').map((l) => l.id)).toEqual([2]);
    expect(collectActiveLogScopes(logs)).toEqual([{ scope: 'sync', count: 1 }]);

    const dirtyStats = makeStats({
      strm_created: Number.NaN,
      strm_updated: Number.POSITIVE_INFINITY,
      strm_deleted: -5,
      meta_deleted_or_gc: Number.NaN,
    });
    expect(
      computeExecutionSummary(
        [['2026-01-01T00:00:00Z', dirtyStats]],
        [['2026-01-01T00:00:00Z', dirtyStats]]
      )
    ).toEqual({
      effectiveCount: 1,
      hiddenEmptyCount: 0,
      created: 0,
      updated: 0,
      deleted: 0,
      gc: 0,
    });

    const dirtyMedia: DashboardMediaResp = {
      emby_connected: false,
      emby_summaries: [],
      latest_items: [],
      recent_added: [
        makeMediaRecord({
          id: Number.NaN,
          media_title: undefined as unknown as string,
          file_name: 'Valid.mkv',
          task_name: 'Movies',
          episode_label: undefined as unknown as string,
        }),
      ],
      recent_deleted: [makeMediaRecord({ id: 5, action: 'deleted', media_title: 'Second' })],
      today_added_count: 1,
      today_deleted_count: 1,
    };
    expect(filterMediaActivities(dirtyMedia, 'ALL', 'undefined')).toEqual([]);
    expect(filterMediaActivities(dirtyMedia, 'ALL', '').map((r) => r.id)).toEqual([5, Number.NaN]);
  });
});
