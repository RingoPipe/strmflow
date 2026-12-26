import { describe, expect, it, vi } from 'vitest';
import type { AccountHealthSnapshot } from '../../types/accounts';
import type { PendingApprovalBatch } from '../../types/tasks';
import { makeConfig, makeDrive, makeOverview, makeTask } from '../../test/fixtures';
import { buildAttentionItems, getHeroStatusMeta } from './dashboardKpiHelpers';

function makeApproval(overrides: Partial<PendingApprovalBatch> = {}): PendingApprovalBatch {
  return {
    id: 'batch-1',
    task_id: 't1',
    task_name: 'Anime',
    created_at: '2026-05-01T10:00:00Z',
    reason: 'circuit_breaker',
    delete_strm_paths: ['/Anime/a.strm'],
    delete_folder_paths: [],
    ...overrides,
  };
}

function makeAccountHealth(overrides: Partial<AccountHealthSnapshot> = {}): AccountHealthSnapshot {
  return {
    account_id: 'a1',
    status: 'healthy',
    inflight: 0,
    total_requests: 10,
    total_errors: 0,
    avg_latency_ms: 80,
    consecutive_failures: 0,
    cooldown_remaining_secs: 0,
    denied_drives: [],
    ...overrides,
  };
}

describe('dashboardKpiHelpers', () => {
  it('derives hero status meta for normal, warning, and critical states', () => {
    expect(getHeroStatusMeta([])).toEqual({
      dotClassName: 'bg-surface-success-solid',
      label: '运行正常',
    });

    expect(
      getHeroStatusMeta([
        { key: 'a', title: 'Warn', detail: 'd', tone: 'warn', onAction: vi.fn() },
        { key: 'b', title: 'Info', detail: 'd', tone: 'neutral', onAction: vi.fn() },
      ])
    ).toEqual({
      dotClassName: 'bg-surface-warning-solid',
      label: '2 项待关注',
    });

    expect(
      getHeroStatusMeta([
        { key: 'a', title: 'Warn', detail: 'd', tone: 'warn', onAction: vi.fn() },
        { key: 'b', title: 'Bad', detail: 'd', tone: 'bad', onAction: vi.fn() },
      ])
    ).toEqual({
      dotClassName: 'bg-surface-danger-solid',
      label: '存在异常需处理',
    });
  });

  it('handles oversized_meta only, mixed approval batches, and fallback records navigation', () => {
    const onNavigate = vi.fn();

    const oversizedOnly = buildAttentionItems({
      overview: makeOverview({ total_drives: 1 }),
      config: makeConfig(),
      mediaData: null,
      drives: [makeDrive()],
      tasks: [makeTask()],
      approvals: [makeApproval({ id: 'b-meta', kind: 'oversized_meta' })],
      accountHealth: [],
      loadingMedia: false,
      loadingOverview: false,
      onNavigate,
    });
    expect(oversizedOnly).toHaveLength(1);
    expect(oversizedOnly[0]?.title).toBe('超大元数据待办审批');
    expect(oversizedOnly[0]?.detail).toBe('1 个超大元数据批次等待勾选拉取或忽略');
    oversizedOnly[0]?.onAction();
    expect(onNavigate).toHaveBeenCalledWith('records');

    const mixed = buildAttentionItems({
      overview: makeOverview({ total_drives: 1 }),
      config: makeConfig(),
      mediaData: null,
      drives: [makeDrive()],
      tasks: [makeTask()],
      approvals: [
        makeApproval({ id: 'b-del' }),
        makeApproval({ id: 'b-meta', kind: 'oversized_meta' }),
      ],
      accountHealth: [makeAccountHealth({ status: 'healthy', denied_drives: ['drv-1'] })],
      loadingMedia: false,
      loadingOverview: false,
      onNavigate,
    });
    expect(mixed.map((item) => item.key)).toEqual(['approvals', 'restricted-accounts']);
    expect(mixed[0]?.title).toBe('待办审批处理');
    expect(mixed[0]?.detail).toBe('1 个熔断删除 · 1 个超大元数据等待处理');
  });

  it('separates media_migration approvals and surfaces failed mounts, watch alerts, and failed workflows', () => {
    const onNavigate = vi.fn();

    const migrationOnly = buildAttentionItems({
      overview: makeOverview({ total_drives: 1 }),
      config: makeConfig(),
      mediaData: null,
      drives: [makeDrive()],
      tasks: [makeTask()],
      approvals: [makeApproval({ id: 'b-mig', kind: 'media_migration' })],
      accountHealth: [],
      loadingMedia: false,
      loadingOverview: false,
      onNavigate,
    });
    expect(migrationOnly).toHaveLength(1);
    expect(migrationOnly[0]?.title).toBe('媒体迁移待办审批');
    expect(migrationOnly[0]?.detail).toBe('1 个媒体迁移批次等待审核放行');

    const healthItems = buildAttentionItems({
      overview: makeOverview({
        total_drives: 1,
        failed_mounts: [
          {
            rule_id: 'r1',
            rule_name: 'CloudMount',
            healthy: false,
            error: 'missing sign file',
            checked_at: '2026-05-01T10:00:00Z',
          },
        ],
        watch_alerts: [
          {
            drive_id: 'drv-1',
            drive_name: 'Media',
            status: 'renewal_failed',
            error: '403',
          },
          {
            drive_id: 'drv-2',
            drive_name: 'TV',
            status: 'expiring_soon',
            remaining_hours: 4,
          },
        ],
        recent_failed_workflows: 2,
      }),
      config: makeConfig(),
      mediaData: null,
      drives: [makeDrive()],
      tasks: [makeTask()],
      approvals: [
        makeApproval({ id: 'b-del' }),
        makeApproval({ id: 'b-meta', kind: 'oversized_meta' }),
        makeApproval({ id: 'b-mig', kind: 'media_migration' }),
      ],
      accountHealth: [],
      loadingMedia: false,
      loadingOverview: false,
      onNavigate,
    });

    expect(healthItems.map((item) => item.key)).toEqual([
      'approvals',
      'failed-mounts',
      'watch-alerts',
      'failed-workflows',
    ]);
    expect(healthItems[0]?.detail).toBe('1 个熔断删除 · 1 个超大元数据 · 1 个媒体迁移等待处理');
    expect(healthItems[1]?.tone).toBe('bad');
    expect(healthItems[2]?.tone).toBe('bad');
    expect(healthItems[2]?.detail).toBe('1 个通道失效或续期失败 · 1 个通道即将到期');
    expect(healthItems[3]?.tone).toBe('warn');

    healthItems[1]?.onAction();
    expect(onNavigate).toHaveBeenCalledWith('storage');
    healthItems[2]?.onAction();
    expect(onNavigate).toHaveBeenCalledWith('drives');
    healthItems[3]?.onAction();
    expect(onNavigate).toHaveBeenCalledWith('workflows');
  });

  it('handles failed mount rule_id fallback, >2 mount truncation, expiring-only/critical-only watch alerts, and suppression edge cases', () => {
    const onNavigate = vi.fn();

    const items = buildAttentionItems({
      overview: makeOverview({
        total_drives: 1,
        failed_mounts: [
          {
            rule_id: 'r1',
            rule_name: '',
            healthy: false,
            error: 'timeout',
            checked_at: '2026-05-01T10:00:00Z',
          },
          {
            rule_id: 'r2',
            rule_name: 'Mount B',
            healthy: false,
            error: 'missing',
            checked_at: '2026-05-01T10:00:00Z',
          },
          {
            rule_id: 'r3',
            rule_name: 'Mount C',
            healthy: false,
            error: 'offline',
            checked_at: '2026-05-01T10:00:00Z',
          },
        ],
        watch_alerts: [
          {
            drive_id: 'drv-1',
            drive_name: 'Drive 1',
            status: 'expiring_soon',
            remaining_hours: 3,
          },
        ],
      }),
      config: makeConfig(),
      mediaData: null,
      drives: [makeDrive()],
      tasks: [
        makeTask({ id: 't-disabled', enabled: false, last_status: '同步失败' }),
        makeTask({ id: 't-empty', enabled: true, last_status: '' }),
      ],
      approvals: [
        makeApproval({ id: 'b-meta', kind: 'oversized_meta' }),
        makeApproval({ id: 'b-mig', kind: 'media_migration' }),
      ],
      accountHealth: [makeAccountHealth({ status: 'healthy', denied_drives: undefined })],
      loadingMedia: false,
      loadingOverview: false,
      onNavigate,
    });

    expect(items.map((item) => item.key)).toEqual(['approvals', 'failed-mounts', 'watch-alerts']);
    expect(items[0]?.detail).toBe('1 个超大元数据 · 1 个媒体迁移等待处理');
    expect(items[1]?.detail).toBe('r1、Mount B 等 3 个挂载点探测失败，可能影响本地同步');
    expect(items[2]?.tone).toBe('warn');
    expect(items[2]?.detail).toBe('1 个通道即将到期');

    const criticalWatchOnly = buildAttentionItems({
      overview: makeOverview({
        total_drives: 0,
        watch_alerts: [
          {
            drive_id: 'drv-1',
            drive_name: 'Drive 1',
            status: 'expired',
          },
          {
            drive_id: 'drv-2',
            drive_name: 'Drive 2',
            status: 'non_https_skipped',
          },
        ],
      }),
      config: makeConfig({
        emby_servers: [
          {
            id: 'e1',
            name: 'Emby 1',
            enabled: true,
            host: 'http://emby:8096',
            public_host: '',
            api_key: 'k',
            time_delay: 0,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: [],
          },
        ],
      }),
      mediaData: {
        emby_connected: false,
        emby_summaries: [],
        latest_items: [],
        recent_added: [],
        recent_deleted: [],
        today_added_count: 0,
        today_deleted_count: 0,
      },
      drives: [],
      tasks: [],
      approvals: [],
      accountHealth: [],
      loadingMedia: true,
      loadingOverview: true,
      onNavigate,
    });

    expect(criticalWatchOnly).toHaveLength(1);
    expect(criticalWatchOnly[0]?.key).toBe('watch-alerts');
    expect(criticalWatchOnly[0]?.tone).toBe('bad');
    expect(criticalWatchOnly[0]?.detail).toBe('2 个通道失效或续期失败');
  });

  it('treats neutral-only attention items as normal hero status and suppresses emby-offline/no-drives when preconditions are absent', () => {
    expect(
      getHeroStatusMeta([
        {
          key: 'no-drives',
          title: '尚未配置云盘目录树',
          detail: 'd',
          tone: 'neutral',
          onAction: vi.fn(),
        },
      ])
    ).toEqual({
      dotClassName: 'bg-surface-success-solid',
      label: '运行正常',
    });

    const onNavigate = vi.fn();
    const onOpenApprovalsModal = vi.fn();
    const items = buildAttentionItems({
      overview: makeOverview({ total_drives: 0 }),
      config: makeConfig({
        emby_servers: [
          {
            id: 'e1',
            name: 'Emby 1',
            enabled: true,
            host: 'http://emby:8096',
            public_host: '',
            api_key: 'k',
            time_delay: 0,
            refresh_on_strm: true,
            refresh_on_metadata: true,
            refresh_on_wash: true,
            path_mappings: [],
          },
        ],
      }),
      mediaData: null,
      drives: [makeDrive()],
      tasks: [],
      approvals: [makeApproval({ id: 'b-1' })],
      accountHealth: [],
      loadingMedia: false,
      loadingOverview: false,
      onNavigate,
      onOpenApprovalsModal,
    });

    expect(items.map((item) => item.key)).toEqual(['approvals']);
    items[0]?.onAction();
    expect(onOpenApprovalsModal).toHaveBeenCalledTimes(1);
    expect(onNavigate).not.toHaveBeenCalled();
  });

  it('guards against malformed arrays, non-finite counts, and whitespace mount names', () => {
    const onNavigate = vi.fn();

    const items = buildAttentionItems({
      overview: makeOverview({
        total_drives: Number.NaN,
        recent_failed_workflows: Number.POSITIVE_INFINITY,
        failed_mounts: [
          {
            rule_id: '   ',
            rule_name: '   ',
            healthy: false,
            error: 'offline',
            checked_at: '2026-05-01T10:00:00Z',
          },
        ],
        watch_alerts: null as unknown as ReturnType<typeof makeOverview>['watch_alerts'],
      }),
      config: {
        ...makeConfig(),
        emby_servers: null as unknown as ReturnType<typeof makeConfig>['emby_servers'],
      },
      mediaData: null,
      drives: null as unknown as ReturnType<typeof makeDrive>[],
      tasks: [
        makeTask({
          id: 't-non-str',
          enabled: true,
          last_status: null as unknown as string,
        }),
      ],
      approvals: null as unknown as PendingApprovalBatch[],
      accountHealth: null as unknown as AccountHealthSnapshot[],
      loadingMedia: false,
      loadingOverview: false,
      onNavigate,
    });

    expect(items.map((item) => item.key)).toEqual(['failed-mounts', 'no-drives']);
    expect(items[0]?.detail).toBe('未命名挂载点探测失败，可能影响本地同步');
  });
});
