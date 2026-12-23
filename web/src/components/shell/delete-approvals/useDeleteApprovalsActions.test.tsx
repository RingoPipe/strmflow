import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { resetActiveJobsStore, setActiveJobsSnapshot } from '../../../stores/activeJobsStore';
import { registerJobPollTrigger, setAppDomainsStateForTest } from '../../../stores/appDomainsStore';
import { installFetchRouter, jsonResponse, makeApproval } from '../../../test/fixtures';
import { useDeleteApprovalsActions } from './useDeleteApprovalsActions';

describe('useDeleteApprovalsActions', () => {
  it('handles API errors across oversized and delete batch mutations without leaking busy state', async () => {
    resetActiveJobsStore();
    const onClose = vi.fn();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    installFetchRouter({
      'POST /api/approvals/meta-err/approve/start': () =>
        jsonResponse({ error: '启动拉取失败' }, 500),
      'DELETE /api/approvals/meta-err': () => jsonResponse({ error: '忽略超大元数据失败' }, 500),
      'POST /api/approvals/del-err/approve': () => jsonResponse({ error: '放行删除失败' }, 500),
      'DELETE /api/approvals/del-err': () => jsonResponse({ error: '忽略删除批次失败' }, 500),
    });

    const oversized = makeApproval({
      id: 'meta-err',
      kind: 'oversized_meta',
      task_id: 'task-meta-err',
      task_name: 'MetaErr',
      delete_folder_paths: [],
      delete_strm_paths: [],
    });
    const delBatch = makeApproval({
      id: 'del-err',
      kind: 'delete_circuit_breaker',
      task_id: 'task-del-err',
      task_name: 'DelErr',
    });

    setAppDomainsStateForTest({ approvals: [oversized, delBatch] });
    const { result } = renderHook(() => useDeleteApprovalsActions({ onClose }));

    await act(async () => {
      await result.current.startApproveOversizedBatch(oversized, ['k-1']);
    });
    expect(result.current.approvalBusyId).toBe('');
    expect(onTriggerJobPoll).not.toHaveBeenCalled();

    await act(async () => {
      await result.current.rejectOversizedBatch(oversized);
      await result.current.rejectOversizedBatch(oversized, { mute: true });
      await result.current.approveDeleteBatch(delBatch);
      await result.current.rejectDeleteBatch(delBatch);
    });
    expect(result.current.approvalBusyId).toBe('');
    expect(onClose).not.toHaveBeenCalled();
  });

  it('falls back to default message when startApproveBatch omits message and tracks active delete jobs', async () => {
    resetActiveJobsStore();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    installFetchRouter({
      'POST /api/approvals/meta-default/approve/start': () => ({
        started: false,
        job_id: '',
        message: '',
      }),
    });

    const oversized = makeApproval({
      id: 'meta-default',
      kind: 'oversized_meta',
      task_id: 'task-default',
      task_name: 'DefaultMsg',
      delete_folder_paths: [],
      delete_strm_paths: [],
    });
    const delBatch = makeApproval({
      id: 'del-running',
      kind: 'delete_circuit_breaker',
      task_id: 'task-del-running',
      task_name: 'RunningDel',
    });

    setActiveJobsSnapshot([
      {
        id: 'job-del-1',
        kind: 'approval_execute',
        target_id: 'task-del-running',
        target_name: 'RunningDel',
        action_label: '放行执行',
        phase: '执行中',
        processed: 0,
        total: 1,
        started_at: '2026-01-01T00:00:00Z',
        state: 'running',
      },
    ]);
    setAppDomainsStateForTest({ approvals: [oversized, delBatch] });

    const { result } = renderHook(() => useDeleteApprovalsActions({ onClose: vi.fn() }));
    expect(result.current.runningBatchIds.has('del-running')).toBe(true);
    expect(result.current.hasAnyRunningApproval).toBe(true);

    await act(async () => {
      await result.current.startApproveOversizedBatch(oversized, ['k-1']);
    });

    await waitFor(() => {
      expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);
    });
    expect(result.current.approvalBusyId).toBe('');
  });

  it('manages batch selections, tracks and prunes running oversized jobs, and completes batch mutations', async () => {
    resetActiveJobsStore();
    const onClose = vi.fn();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    let rejectAllCalls = 0;
    installFetchRouter({
      'GET /api/approvals': () => [],
      'POST /api/approvals/meta-ok/approve/start': () => ({
        started: true,
        job_id: 'job-meta-1',
        message: '已启动拉取',
      }),
      'DELETE /api/approvals/meta-ok': () => ({ ok: true }),
      'POST /api/approvals/del-ok/approve': () => ({
        strm_deleted: 3,
        meta_deleted_or_gc: 2,
      }),
      'DELETE /api/approvals/del-ok': () => {
        rejectAllCalls += 1;
        return { ok: true };
      },
    });

    const oversized = makeApproval({
      id: 'meta-ok',
      kind: 'oversized_meta',
      task_id: 'task-meta-ok',
      task_name: 'MetaOk',
      delete_folder_paths: [],
      delete_strm_paths: [],
    });
    const delBatch = makeApproval({
      id: 'del-ok',
      kind: 'delete_circuit_breaker',
      task_id: 'task-del-ok',
      task_name: 'DelOk',
    });

    setAppDomainsStateForTest({ approvals: [oversized, delBatch] });
    const { result, rerender } = renderHook(() => useDeleteApprovalsActions({ onClose }));

    act(() => {
      result.current.toggleItem('meta-ok', 'k-1');
    });
    expect(result.current.selectedByBatch['meta-ok']).toEqual({ 'k-1': true });

    act(() => {
      result.current.setBatchAll('meta-ok', ['k-1', 'k-2'], true);
    });
    expect(result.current.selectedByBatch['meta-ok']).toEqual({ 'k-1': true, 'k-2': true });

    await act(async () => {
      await result.current.startApproveOversizedBatch(oversized, ['k-1', 'k-2']);
    });
    expect(result.current.selectedByBatch['meta-ok']).toBeUndefined();
    expect(result.current.runningBatchIds.has('meta-ok')).toBe(true);

    // Pruning removes tracked job once the batch leaves the approvals list
    act(() => {
      setAppDomainsStateForTest({ approvals: [delBatch] });
    });
    rerender();
    expect(result.current.runningBatchIds.has('meta-ok')).toBe(false);

    act(() => {
      setAppDomainsStateForTest({ approvals: [oversized, delBatch] });
    });
    rerender();

    await act(async () => {
      await result.current.approveDeleteBatch(delBatch);
      await result.current.rejectDeleteBatch(delBatch);
      await result.current.rejectOversizedBatch(oversized);
      await result.current.rejectOversizedBatch(oversized, { mute: true });
      await result.current.rejectAllBatches();
    });

    expect(rejectAllCalls).toBeGreaterThanOrEqual(2);
    expect(onClose).toHaveBeenCalledTimes(1);
    expect(result.current.approvalBusyId).toBe('');
  });
});
