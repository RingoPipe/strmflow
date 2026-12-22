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
});
