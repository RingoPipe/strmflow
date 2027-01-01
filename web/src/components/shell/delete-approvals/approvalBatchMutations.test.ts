import { beforeEach, describe, expect, it, vi } from 'vitest';
import { registerJobPollTrigger, setAppDomainsStateForTest } from '../../../stores/appDomainsStore';
import { resetActiveJobsStore } from '../../../stores/activeJobsStore';
import { clearAllToasts, getToasts } from '../../../stores/toastStore';
import { installFetchRouter, jsonResponse, makeApproval } from '../../../test/fixtures';
import { createApprovalBatchActions } from './approvalBatchMutations';

describe('createApprovalBatchActions', () => {
  beforeEach(() => {
    resetActiveJobsStore();
    clearAllToasts();
    setAppDomainsStateForTest({ approvals: [] });
  });

  it('aborts silently on error when component unmounts or session epoch changes mid-request', async () => {
    let mounted = true;
    const setApprovalBusyId = vi.fn();

    let rejectReq!: (reason?: unknown) => void;
    installFetchRouter({
      'DELETE /api/approvals/b-1': () =>
        new Promise<never>((_resolve, reject) => {
          rejectReq = reject;
        }),
    });

    const actions = createApprovalBatchActions({
      approvals: [makeApproval({ id: 'b-1' })],
      isMounted: () => mounted,
      setApprovalBusyId,
      clearBatchSelectionById: vi.fn(),
      markBatchRunningJob: vi.fn(),
      onClose: vi.fn(),
    });

    const promise = actions.rejectDeleteBatch(makeApproval({ id: 'b-1' }));
    mounted = false;
    rejectReq(new Error('network down'));
    await promise;

    expect(getToasts()).toHaveLength(0);
    expect(setApprovalBusyId).toHaveBeenCalledTimes(1);
    expect(setApprovalBusyId).toHaveBeenCalledWith('b-1');
  });

  it('stops rejectAllBatches when session resets before loop finishes or right after last item', async () => {
    const onClose = vi.fn();
    const setApprovalBusyId = vi.fn();
    let resolveLast!: (val: { ok: boolean }) => void;

    installFetchRouter({
      'DELETE /api/approvals/b-1': () => ({ ok: true }),
      'DELETE /api/approvals/b-2': () =>
        new Promise<{ ok: boolean }>((resolve) => {
          resolveLast = resolve;
        }),
      'GET /api/approvals': () => [],
    });

    const actions = createApprovalBatchActions({
      approvals: [makeApproval({ id: 'b-1' }), makeApproval({ id: 'b-2' })],
      isMounted: () => true,
      setApprovalBusyId,
      clearBatchSelectionById: vi.fn(),
      markBatchRunningJob: vi.fn(),
      onClose,
    });

    const promise = actions.rejectAllBatches();
    await vi.waitFor(() => {
      expect(resolveLast).toBeDefined();
    });

    // Advance session epoch before final request resolves.
    resetActiveJobsStore();
    resolveLast({ ok: true });
    await promise;

    expect(onClose).not.toHaveBeenCalled();
    expect(getToasts()).toHaveLength(0);
    expect(setApprovalBusyId).toHaveBeenLastCalledWith('');
  });

  it('handles startApproveOversizedBatch when backend returns started=false and rejectOversizedBatch without mute', async () => {
    const clearBatchSelectionById = vi.fn();
    const markBatchRunningJob = vi.fn();
    const onTriggerJobPoll = vi.fn();
    registerJobPollTrigger(onTriggerJobPoll);

    const calls = installFetchRouter({
      'POST /api/approvals/meta-1/approve/start': () => ({
        started: false,
        job_id: '',
        message: '',
      }),
      'DELETE /api/approvals/meta-1': () => ({ ok: true }),
      'GET /api/approvals': () => [],
    });

    const batch = makeApproval({ id: 'meta-1', kind: 'oversized_meta', task_name: 'Anime' });
    const actions = createApprovalBatchActions({
      approvals: [batch],
      isMounted: () => true,
      setApprovalBusyId: vi.fn(),
      clearBatchSelectionById,
      markBatchRunningJob,
      onClose: vi.fn(),
    });

    await actions.startApproveOversizedBatch(batch, ['k-1']);
    expect(clearBatchSelectionById).toHaveBeenCalledWith('meta-1');
    expect(markBatchRunningJob).not.toHaveBeenCalled();
    expect(onTriggerJobPoll).toHaveBeenCalledTimes(1);
    expect(getToasts()[0]?.text).toContain('已提交后台流式拉取 1 个超大元数据');

    clearAllToasts();
    await actions.rejectOversizedBatch(batch);
    expect(calls.some((c) => c.method === 'DELETE' && c.url === '/api/approvals/meta-1')).toBe(
      true
    );
    expect(getToasts()[0]?.text).toBe('已全部忽略（后续不再对这些文件重复提醒）');
  });

  it('notifies error toast when approveDeleteBatch fails while session is still active', async () => {
    installFetchRouter({
      'POST /api/approvals/del-1/approve': () => jsonResponse({ error: '审批执行失败' }, 500),
    });

    const batch = makeApproval({ id: 'del-1' });
    const actions = createApprovalBatchActions({
      approvals: [batch],
      isMounted: () => true,
      setApprovalBusyId: vi.fn(),
      clearBatchSelectionById: vi.fn(),
      markBatchRunningJob: vi.fn(),
      onClose: vi.fn(),
    });

    await actions.approveDeleteBatch(batch);
    expect(getToasts()).toHaveLength(1);
    expect(getToasts()[0]).toMatchObject({ type: 'error', text: '审批执行失败' });
  });

  it('guards concurrent mutations, empty inputs, nullish responses, and follow-up refresh failures', async () => {
    let resolveFirst!: (val: { strm_deleted: number }) => void;
    const calls = installFetchRouter({
      'POST /api/approvals/del-1/approve': () =>
        new Promise<{ strm_deleted: number }>((resolve) => {
          resolveFirst = resolve;
        }),
      'DELETE /api/approvals/b-1': () => ({ ok: true }),
      'DELETE /api/approvals/b-2': () => jsonResponse({ error: 'second failed' }, 500),
      'GET /api/approvals': () => jsonResponse({ error: 'refresh failed' }, 500),
    });

    const emptyActions = createApprovalBatchActions({
      approvals: [],
      isMounted: () => true,
      setApprovalBusyId: vi.fn(),
      clearBatchSelectionById: vi.fn(),
      markBatchRunningJob: vi.fn(),
      onClose: vi.fn(),
    });

    // Empty approvals and empty/blank selected keys or batch IDs are no-ops.
    await emptyActions.rejectAllBatches();
    await emptyActions.startApproveOversizedBatch(makeApproval({ id: 'm-1' }), ['', '   ']);
    await emptyActions.rejectOversizedBatch(makeApproval({ id: '' }));
    await emptyActions.approveDeleteBatch(makeApproval({ id: '' }));
    await emptyActions.rejectDeleteBatch(makeApproval({ id: '' }));
    expect(calls).toHaveLength(0);

    // Concurrent calls while busyRef is active are dropped.
    const batch = makeApproval({ id: 'del-1' });
    const actions = createApprovalBatchActions({
      approvals: [makeApproval({ id: 'b-1' }), makeApproval({ id: 'b-2' })],
      isMounted: () => true,
      setApprovalBusyId: vi.fn(),
      clearBatchSelectionById: vi.fn(),
      markBatchRunningJob: vi.fn(),
      onClose: vi.fn(),
    });

    const firstPromise = actions.approveDeleteBatch(batch);
    const secondPromise = actions.approveDeleteBatch(batch);
    await vi.waitFor(() => {
      expect(resolveFirst).toBeDefined();
    });
    resolveFirst(undefined as unknown as { strm_deleted: number });
    await Promise.all([firstPromise, secondPromise]);

    expect(calls.filter((c) => c.url === '/api/approvals/del-1/approve')).toHaveLength(1);
    expect(getToasts()[0]?.text).toBe('已放行删除 0 个 STRM');

    // Partial rejectAllBatches failure with failing follow-up refresh does not throw.
    clearAllToasts();
    await expect(actions.rejectAllBatches()).resolves.toBeUndefined();
    expect(getToasts()[0]).toMatchObject({ type: 'error', text: 'second failed' });
  });
});
