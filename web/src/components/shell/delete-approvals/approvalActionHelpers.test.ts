import { describe, expect, it } from 'vitest';
import type { ActiveJob } from '../../../types/common';
import { makeApproval } from '../../../test/fixtures';
import {
  clearBatchSelection,
  computeRunningBatchIds,
  formatApproveDeleteMessage,
  formatRejectAllMessage,
  formatRejectOversizedMessage,
  formatStartApproveOversizedMessage,
  pruneRunningJobByBatch,
  setBatchSelection,
  toggleBatchItemSelection,
} from './approvalActionHelpers';

function makeActiveJob(overrides: Partial<ActiveJob> = {}): ActiveJob {
  return {
    id: 'job-1',
    kind: 'approval_execute',
    target_id: 'task-1',
    target_name: 'Movies',
    action_label: '放行拉取超大元数据',
    phase: 'downloading',
    processed: 0,
    total: 1,
    started_at: '2026-01-01T00:00:00Z',
    state: 'running',
    ...overrides,
  };
}

describe('approvalActionHelpers', () => {
  it('prunes finished or absent batch jobs while preserving active or pending entries', () => {
    const empty: Record<string, string> = {};
    expect(pruneRunningJobByBatch(empty, [], [], () => false)).toBe(empty);

    const approvals = [
      makeApproval({ id: 'b-active' }),
      makeApproval({ id: 'b-pending' }),
      makeApproval({ id: 'b-done' }),
    ];
    const activeJobs = [makeActiveJob({ id: 'job-active' })];
    const initial = {
      'b-active': 'job-active',
      'b-pending': 'job-pending',
      'b-done': 'job-done',
      'b-gone': 'job-active',
    };

    const pruned = pruneRunningJobByBatch(
      initial,
      approvals,
      activeJobs,
      (id) => id === 'job-pending'
    );
    expect(pruned).toEqual({
      'b-active': 'job-active',
      'b-pending': 'job-pending',
    });

    // Returns the exact previous reference when nothing changes.
    expect(
      pruneRunningJobByBatch(pruned, approvals, activeJobs, (id) => id === 'job-pending')
    ).toBe(pruned);
  });

  it('computes running batch IDs from tracked jobs and matching active approval_execute jobs', () => {
    const approvals = [
      makeApproval({ id: 'b-tracked', task_id: 't-1' }),
      makeApproval({ id: 'b-by-task', task_id: 't-2' }),
      makeApproval({ id: 'b-no-task', task_id: '' }),
      makeApproval({ id: 'b-other-kind', task_id: 't-3' }),
    ];
    const activeJobs = [
      makeActiveJob({ id: 'job-2', kind: 'approval_execute', target_id: 't-2' }),
      makeActiveJob({ id: 'job-3', kind: 'sync', target_id: 't-3' }),
      makeActiveJob({ id: 'job-4', kind: 'approval_execute', target_id: '' }),
    ];

    const running = computeRunningBatchIds(approvals, activeJobs, { 'b-tracked': 'job-tracked' });
    expect([...running]).toEqual(['b-tracked', 'b-by-task']);
  });

  it('toggles, sets, and clears batch item selections immutably', () => {
    const toggledOnce = toggleBatchItemSelection({}, 'b-1', 'k-1');
    expect(toggledOnce).toEqual({ 'b-1': { 'k-1': true } });

    const toggledTwice = toggleBatchItemSelection(toggledOnce, 'b-1', 'k-1');
    expect(toggledTwice).toEqual({ 'b-1': { 'k-1': false } });

    const allSet = setBatchSelection(toggledTwice, 'b-1', ['k-1', 'k-2'], true);
    expect(allSet).toEqual({ 'b-1': { 'k-1': true, 'k-2': true } });

    expect(clearBatchSelection(allSet, 'missing')).toBe(allSet);
    expect(clearBatchSelection(allSet, 'b-1')).toEqual({});
  });

  it('formats approval toast messages for all variants', () => {
    expect(formatRejectAllMessage(3)).toBe('已忽略全部 3 条待办批次');
    expect(formatStartApproveOversizedMessage('自定义提示', 2)).toBe('自定义提示');
    expect(formatStartApproveOversizedMessage(undefined, 2)).toBe(
      '已提交后台流式拉取 2 个超大元数据，可在顶部任务栏查看实时进度'
    );
    expect(formatRejectOversizedMessage('Anime', true)).toBe(
      '已忽略并关闭任务「Anime」的超大元数据提醒'
    );
    expect(formatRejectOversizedMessage('Anime', false)).toBe(
      '已全部忽略（后续不再对这些文件重复提醒）'
    );
    expect(formatApproveDeleteMessage(5, 2)).toBe('已放行删除 5 个 STRM、2 个元数据');
    expect(formatApproveDeleteMessage(5, 0)).toBe('已放行删除 5 个 STRM');
    expect(formatApproveDeleteMessage(5)).toBe('已放行删除 5 个 STRM');
  });
});
