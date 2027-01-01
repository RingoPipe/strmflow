import { describe, expect, it } from 'vitest';
import { makeApproval } from '../../../test/fixtures';
import {
  buildPendingDeletePaths,
  formatBreakerDisplay,
  formatByteSize,
  formatPendingPathsSummary,
  getApprovalsModalTitle,
  isEmbyWebhookBatch,
} from './approvalFormatters';

describe('approvalFormatters', () => {
  it('formats byte sizes across B, KB, MB, GB, and non-positive values', () => {
    expect(formatByteSize(-10)).toBe('0 B');
    expect(formatByteSize(0)).toBe('0 B');
    expect(formatByteSize(512)).toBe('512 B');
    expect(formatByteSize(2048)).toBe('2 KB');
    expect(formatByteSize(5 * 1024 * 1024)).toBe('5.0 MB');
    expect(formatByteSize(2.5 * 1024 * 1024 * 1024)).toBe('2.50 GB');
  });

  it('formats circuit breaker metadata for count, ratio, wipeout, and unsupported rules', () => {
    expect(
      formatBreakerDisplay({
        rule: 'count',
        current_net_deletes: 25,
        recent_net_deletes: 0,
        window_minutes: 0,
        threshold_count: 20,
        threshold_ratio: 0.2,
        total_existing_strms: 100,
      })
    ).toEqual({
      badge: '数量超限',
      metrics: ['净删 25 / 20'],
    });

    expect(
      formatBreakerDisplay({
        rule: 'count',
        current_net_deletes: 10,
        recent_net_deletes: 15,
        window_minutes: 15,
        threshold_count: 20,
        threshold_ratio: 0.2,
        total_existing_strms: 100,
      })
    ).toEqual({
      badge: '15m 窗口超限',
      metrics: ['15m 累计 25 / 20', '本次待删 10', '前序已删 15'],
    });

    expect(
      formatBreakerDisplay({
        rule: 'ratio',
        current_net_deletes: 30,
        recent_net_deletes: 10,
        window_minutes: 30,
        threshold_count: 100,
        threshold_ratio: 0.25,
        total_existing_strms: 100,
      })
    ).toEqual({
      badge: '30m 比例超限',
      metrics: ['30m 累计 40 / 100 (40.0% > 25%)', '本次待删 30', '前序已删 10'],
    });

    expect(
      formatBreakerDisplay({
        rule: 'ratio',
        current_net_deletes: 30,
        recent_net_deletes: 0,
        window_minutes: 0,
        threshold_count: 100,
        threshold_ratio: 0.25,
        total_existing_strms: 0,
      })
    ).toBeNull();

    expect(
      formatBreakerDisplay({
        rule: 'wipeout',
        current_net_deletes: 80,
        recent_net_deletes: 40,
        window_minutes: 10,
        threshold_count: 200,
        threshold_ratio: 0.3,
        total_existing_strms: 120,
      })
    ).toEqual({
      badge: '清空保护',
      metrics: ['10m 累计 120 / 120', '本次待删 80', '前序已删 40'],
    });

    expect(
      formatBreakerDisplay({
        rule: 'unknown',
        current_net_deletes: 1,
        recent_net_deletes: 0,
        window_minutes: 0,
        threshold_count: 10,
        threshold_ratio: 0.2,
        total_existing_strms: 50,
      })
    ).toBeNull();
  });

  it('builds pending delete path summaries, detects Emby Webhook origin, and formats modal titles', () => {
    expect(formatPendingPathsSummary(2, 3)).toBe('本次待删路径 (2 目录 · 3 文件)');
    expect(formatPendingPathsSummary(2, 0)).toBe('本次待删路径 (2 目录)');
    expect(formatPendingPathsSummary(0, 4)).toBe('本次待删路径 (4)');

    const batch = makeApproval({
      delete_folder_paths: ['/data/dir'],
      delete_strm_paths: ['/data/a.strm'],
      delete_meta_paths: ['/data/a.nfo'],
      breaker_meta: {
        rule: 'count',
        source: 'emby_webhook',
        current_net_deletes: 1,
        recent_net_deletes: 0,
        window_minutes: 0,
        threshold_count: 1,
        threshold_ratio: 0.1,
        total_existing_strms: 10,
      },
    });
    expect(buildPendingDeletePaths(batch)).toEqual({
      folderCount: 1,
      fileCount: 2,
      allPaths: ['[目录] /data/dir', '[STRM] /data/a.strm', '[元数据] /data/a.nfo'],
    });
    expect(isEmbyWebhookBatch(batch)).toBe(true);
    expect(
      isEmbyWebhookBatch(makeApproval({ reason: 'Emby Webhook 触发', breaker_meta: null }))
    ).toBe(true);
    expect(isEmbyWebhookBatch(makeApproval({ reason: '常规同步', breaker_meta: null }))).toBe(
      false
    );

    expect(getApprovalsModalTitle(3, true, true)).toBe('待办审批 (3)');
    expect(getApprovalsModalTitle(2, true, false)).toBe('超大元数据待办 (2)');
    expect(getApprovalsModalTitle(1, false, true)).toBe('防炸库熔断 · 待确认删除 (1)');
    expect(getApprovalsModalTitle(0, false, false)).toBe('防炸库熔断 · 待确认删除 (0)');
  });

  it('handles non-finite byte sizes and malformed nullish batch path or reason fields safely', () => {
    expect(formatByteSize(Number.NaN)).toBe('0 B');
    expect(formatByteSize(Number.POSITIVE_INFINITY)).toBe('0 B');

    const malformed = {
      ...makeApproval(),
      delete_folder_paths: undefined,
      delete_strm_paths: null,
      delete_meta_paths: undefined,
      reason: undefined,
    } as unknown as Parameters<typeof buildPendingDeletePaths>[0];

    expect(buildPendingDeletePaths(malformed)).toEqual({
      folderCount: 0,
      fileCount: 0,
      allPaths: [],
    });
    expect(isEmbyWebhookBatch(malformed)).toBe(false);
  });
});
