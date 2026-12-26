import React from 'react';
import { act, renderHook, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { workflowsApi } from '../../api/workflows';
import { getActiveJobsSessionEpoch, resetActiveJobsStore } from '../../stores/activeJobsStore';
import { registerJobPollTrigger } from '../../stores/appDomainsStore';
import { getToasts, resetToastStore } from '../../stores/toastStore';
import { makeWorkflow } from '../../test/fixtures';
import type { WorkflowRunRecord } from '../../types/workflows';
import { ConfirmProvider } from '../ui/ConfirmDialog';
import { useWorkflowJobPollTimer } from './useWorkflowJobPollTimer';
import { useWorkflowLifecycleMutations } from './useWorkflowLifecycleMutations';
import { useWorkflowRunMutation } from './useWorkflowRunMutation';
import { useWorkflowRunPolling } from './useWorkflowRunPolling';
import { useWorkflowRuns } from './useWorkflowRuns';
import { useWorkflowTokenMutation } from './useWorkflowTokenMutation';
import { ASYNC_RUN_POLL_DELAYS_MS } from './workflowPersistenceHelpers';

function confirmWrapper({ children }: { children: React.ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

function makeRunRecord(overrides: Partial<WorkflowRunRecord> = {}): WorkflowRunRecord {
  return {
    id: 'run-1',
    workflow_id: 'wf-1',
    workflow_name: 'Pipeline A',
    trigger_source: 'manual',
    status: 'success',
    started_at: '2026-01-01T03:00:00Z',
    duration_ms: 1200,
    summary: 'Done',
    node_runs: [],
    ...overrides,
  };
}

describe('useWorkflowJobPollTimer', () => {
  afterEach(() => {
    vi.useRealTimers();
    registerJobPollTrigger(null);
  });

  it('triggers job poll when session is active, suppresses when stale, and cancels on clear', () => {
    vi.useFakeTimers();
    const pollSpy = vi.fn();
    registerJobPollTrigger(pollSpy);

    let sessionActive = true;
    const { result } = renderHook(() => useWorkflowJobPollTimer(() => sessionActive));

    act(() => {
      result.current.scheduleJobPoll(1, 50);
      vi.advanceTimersByTime(50);
    });
    expect(pollSpy).toHaveBeenCalledTimes(1);

    sessionActive = false;
    act(() => {
      result.current.scheduleJobPoll(1, 50);
      vi.advanceTimersByTime(50);
    });
    expect(pollSpy).toHaveBeenCalledTimes(1);

    sessionActive = true;
    act(() => {
      result.current.scheduleJobPoll(1, 50);
      result.current.clearJobPollTimer();
      vi.advanceTimersByTime(100);
    });
    expect(pollSpy).toHaveBeenCalledTimes(1);
  });
});

describe('useWorkflowTokenMutation', () => {
  afterEach(() => {
    resetToastStore();
    resetActiveJobsStore();
  });

  it('no-ops without draft, handles cancel confirmation, API failure, and missing token response', async () => {
    const user = userEvent.setup();
    const rotateSpy = vi.spyOn(workflowsApi, 'rotateWorkflowToken');

    try {
      const mountedRef = { current: true };
      const { result: nullResult } = renderHook(
        () =>
          useWorkflowTokenMutation({
            draft: null,
            mountedRef,
            isSessionActive: () => true,
          }),
        { wrapper: confirmWrapper }
      );
      await act(async () => {
        await nullResult.current.rotateWebhookToken();
      });
      expect(rotateSpy).not.toHaveBeenCalled();

      const draft = makeWorkflow({ id: 'wf-tok', name: 'Token Flow' });
      const { result } = renderHook(
        () =>
          useWorkflowTokenMutation({
            draft,
            mountedRef,
            isSessionActive: () => true,
          }),
        { wrapper: confirmWrapper }
      );

      // Cancel confirmation dialog
      let pending!: Promise<void>;
      act(() => {
        pending = result.current.rotateWebhookToken();
      });
      await user.click(await screen.findByRole('button', { name: '取消' }));
      await act(async () => {
        await pending;
      });
      expect(rotateSpy).not.toHaveBeenCalled();

      // Confirm then API throws error
      rotateSpy.mockRejectedValueOnce(new Error('rotate failed'));
      act(() => {
        pending = result.current.rotateWebhookToken();
      });
      await user.click(await screen.findByRole('button', { name: '确认重置' }));
      await act(async () => {
        await pending;
      });
      expect(getToasts().at(-1)).toMatchObject({ type: 'error', text: 'rotate failed' });
      expect(result.current.rotatingToken).toBe(false);

      // Confirm and API succeeds without returning a webhook_token
      rotateSpy.mockResolvedValueOnce(makeWorkflow({ id: 'wf-tok', webhook_token: '' }));
      act(() => {
        pending = result.current.rotateWebhookToken();
      });
      await user.click(await screen.findByRole('button', { name: '确认重置' }));
      await act(async () => {
        await pending;
      });
      expect(result.current.revealedTokens['wf-tok']).toBeUndefined();
      expect(getToasts().at(-1)?.type).toBe('success');
    } finally {
      rotateSpy.mockRestore();
    }
  });
});

describe('useWorkflowLifecycleMutations', () => {
  afterEach(() => {
    resetToastStore();
    resetActiveJobsStore();
  });

  it('handles !draft save/delete no-ops, dirty create cancellation, delete cancellation, and create API error', async () => {
    const user = userEvent.setup();
    const createSpy = vi.spyOn(workflowsApi, 'createWorkflow');
    const deleteSpy = vi.spyOn(workflowsApi, 'deleteWorkflow');

    try {
      const mountedRef = { current: true };
      const { result: emptyResult } = renderHook(
        () =>
          useWorkflowLifecycleMutations({
            workflowsCount: 0,
            draft: null,
            dirty: false,
            mountedRef,
            isSessionActive: () => true,
            setWorkflows: vi.fn(),
            markSaved: vi.fn(),
            loadWorkflows: vi.fn().mockResolvedValue(undefined),
            cancelRunPolling: vi.fn(),
            onResetSelection: vi.fn(),
            onWorkflowCreated: vi.fn(),
            onRevealToken: vi.fn(),
          }),
        { wrapper: confirmWrapper }
      );

      let saved = true;
      await act(async () => {
        saved = await emptyResult.current.saveDraft();
        await emptyResult.current.deleteCurrentWorkflow();
      });
      expect(saved).toBe(false);
      expect(deleteSpy).not.toHaveBeenCalled();

      const draft = makeWorkflow({ id: 'wf-life', name: 'Lifecycle Flow' });
      const { result } = renderHook(
        () =>
          useWorkflowLifecycleMutations({
            workflowsCount: 1,
            draft,
            dirty: true,
            mountedRef,
            isSessionActive: () => true,
            setWorkflows: vi.fn(),
            markSaved: vi.fn(),
            loadWorkflows: vi.fn().mockResolvedValue(undefined),
            cancelRunPolling: vi.fn(),
            onResetSelection: vi.fn(),
            onWorkflowCreated: vi.fn(),
            onRevealToken: vi.fn(),
          }),
        { wrapper: confirmWrapper }
      );

      // Cancel dirty create
      let pending!: Promise<void>;
      act(() => {
        pending = result.current.createNewWorkflow();
      });
      await user.click(await screen.findByRole('button', { name: '取消' }));
      await act(async () => {
        await pending;
      });
      expect(createSpy).not.toHaveBeenCalled();

      // Confirm dirty create -> API error
      createSpy.mockRejectedValueOnce(new Error('create boom'));
      act(() => {
        pending = result.current.createNewWorkflow();
      });
      await user.click(await screen.findByRole('button', { name: '放弃修改并新建' }));
      await act(async () => {
        await pending;
      });
      expect(getToasts().at(-1)).toMatchObject({ type: 'error', text: 'create boom' });

      // Cancel delete confirmation
      act(() => {
        pending = result.current.deleteCurrentWorkflow();
      });
      await user.click(await screen.findByRole('button', { name: '取消' }));
      await act(async () => {
        await pending;
      });
      expect(deleteSpy).not.toHaveBeenCalled();
    } finally {
      createSpy.mockRestore();
      deleteSpy.mockRestore();
    }
  });

  it('skips markSaved when active workflow switched mid-save and resets selection on delete', async () => {
    const user = userEvent.setup();
    const updateSpy = vi.spyOn(workflowsApi, 'updateWorkflow');
    const deleteSpy = vi.spyOn(workflowsApi, 'deleteWorkflow');

    try {
      const mountedRef = { current: true };
      const activeIdRef = { current: 'wf-1' };
      const markSaved = vi.fn();
      const setWorkflows = vi.fn();
      const onResetSelection = vi.fn();
      const loadWorkflows = vi.fn().mockResolvedValue(undefined);
      const draft = makeWorkflow({ id: 'wf-1', name: 'Original' });
      const savedCopy = makeWorkflow({ id: 'wf-1', name: 'Saved' });

      updateSpy.mockImplementationOnce(async () => {
        activeIdRef.current = 'wf-2';
        return savedCopy;
      });
      deleteSpy.mockResolvedValueOnce(undefined);

      const { result } = renderHook(
        () =>
          useWorkflowLifecycleMutations({
            workflowsCount: 2,
            draft,
            dirty: true,
            activeIdRef,
            mountedRef,
            isSessionActive: () => true,
            setWorkflows,
            markSaved,
            loadWorkflows,
            cancelRunPolling: vi.fn(),
            onResetSelection,
            onWorkflowCreated: vi.fn(),
            onRevealToken: vi.fn(),
          }),
        { wrapper: confirmWrapper }
      );

      let ok = false;
      await act(async () => {
        ok = await result.current.saveDraft();
      });
      expect(ok).toBe(true);
      expect(markSaved).not.toHaveBeenCalled();
      expect(setWorkflows).toHaveBeenCalledTimes(1);

      let deletePending!: Promise<void>;
      act(() => {
        deletePending = result.current.deleteCurrentWorkflow();
      });
      await user.click(await screen.findByRole('button', { name: '确认删除' }));
      await act(async () => {
        await deletePending;
      });
      expect(deleteSpy).toHaveBeenCalledWith('wf-1');
      expect(onResetSelection).toHaveBeenCalledTimes(1);
      expect(loadWorkflows).toHaveBeenCalledTimes(1);
    } finally {
      updateSpy.mockRestore();
      deleteSpy.mockRestore();
    }
  });

  it('prevents concurrent saveDraft re-entry while a save request is in flight', async () => {
    let resolveSave!: (wf: ReturnType<typeof makeWorkflow>) => void;
    const draft = makeWorkflow({ id: 'wf-1', name: 'Concurrent Save Flow' });
    const updateSpy = vi.spyOn(workflowsApi, 'updateWorkflow').mockImplementation(
      () =>
        new Promise((resolve) => {
          resolveSave = resolve;
        })
    );

    try {
      const mountedRef = { current: true };
      const { result } = renderHook(
        () =>
          useWorkflowLifecycleMutations({
            workflowsCount: 1,
            draft,
            dirty: true,
            activeIdRef: { current: 'wf-1' },
            mountedRef,
            isSessionActive: () => true,
            setWorkflows: vi.fn(),
            markSaved: vi.fn(),
            loadWorkflows: vi.fn().mockResolvedValue(undefined),
            cancelRunPolling: vi.fn(),
            onResetSelection: vi.fn(),
            onWorkflowCreated: vi.fn(),
            onRevealToken: vi.fn(),
          }),
        { wrapper: confirmWrapper }
      );

      let first!: Promise<boolean>;
      let second!: Promise<boolean>;
      act(() => {
        first = result.current.saveDraft();
        second = result.current.saveDraft();
      });

      expect(updateSpy).toHaveBeenCalledTimes(1);
      expect(await second).toBe(false);

      await act(async () => {
        resolveSave(draft);
        expect(await first).toBe(true);
      });
      expect(result.current.saving).toBe(false);
    } finally {
      updateSpy.mockRestore();
    }
  });
});

describe('useWorkflowRunMutation', () => {
  afterEach(() => {
    resetToastStore();
    resetActiveJobsStore();
  });

  it('handles !draft no-op, dirty save failure, AbortError suppression, and workflow switch mid-run', async () => {
    const runSpy = vi.spyOn(workflowsApi, 'runWorkflow');
    const listSpy = vi.spyOn(workflowsApi, 'listWorkflows');

    try {
      const mountedRef = { current: true };
      const activeIdRef = { current: 'wf-1' };
      const saveDraft = vi.fn().mockResolvedValue(false);
      const loadRuns = vi.fn().mockResolvedValue(undefined);
      const setWorkflows = vi.fn();
      const onShowRuns = vi.fn();

      const { result: nullResult } = renderHook(() =>
        useWorkflowRunMutation({
          draft: null,
          dirty: false,
          activeIdRef,
          mountedRef,
          isSessionActive: () => true,
          setWorkflows,
          saveDraft,
          loadRuns,
          setActiveRunId: vi.fn(),
          cancelRunPolling: vi.fn(),
          startRunPolling: vi.fn(),
          clearJobPollTimer: vi.fn(),
          scheduleJobPoll: vi.fn(),
          onShowRuns,
        })
      );
      await act(async () => {
        await nullResult.current.runCurrentWorkflow();
      });
      expect(runSpy).not.toHaveBeenCalled();

      // Dirty save fails -> aborts run before API call
      const draft = makeWorkflow({ id: 'wf-1', name: 'Run Flow' });
      const { result: dirtyFailResult } = renderHook(() =>
        useWorkflowRunMutation({
          draft,
          dirty: true,
          activeIdRef,
          mountedRef,
          isSessionActive: () => true,
          setWorkflows,
          saveDraft,
          loadRuns,
          setActiveRunId: vi.fn(),
          cancelRunPolling: vi.fn(),
          startRunPolling: vi.fn(),
          clearJobPollTimer: vi.fn(),
          scheduleJobPoll: vi.fn(),
          onShowRuns,
        })
      );
      await act(async () => {
        await dirtyFailResult.current.runCurrentWorkflow();
      });
      expect(saveDraft).toHaveBeenCalledTimes(1);
      expect(runSpy).not.toHaveBeenCalled();

      // AbortError is silently ignored
      const abortErr = new DOMException('Aborted', 'AbortError');
      runSpy.mockRejectedValueOnce(abortErr);
      const { result } = renderHook(() =>
        useWorkflowRunMutation({
          draft,
          dirty: false,
          activeIdRef,
          mountedRef,
          isSessionActive: () => true,
          setWorkflows,
          saveDraft,
          loadRuns,
          setActiveRunId: vi.fn(),
          cancelRunPolling: vi.fn(),
          startRunPolling: vi.fn(),
          clearJobPollTimer: vi.fn(),
          scheduleJobPoll: vi.fn(),
          onShowRuns,
        })
      );
      await act(async () => {
        await result.current.runCurrentWorkflow();
      });
      expect(getToasts()).toHaveLength(0);

      // Sync run finishes after user switched activeId -> skips loadRuns/onShowRuns but still refreshes workflows
      runSpy.mockImplementationOnce(async () => {
        activeIdRef.current = 'wf-2';
        return makeRunRecord({ id: 'run-sync', status: 'success' });
      });
      listSpy.mockResolvedValueOnce([draft]);
      await act(async () => {
        await result.current.runCurrentWorkflow();
      });
      expect(loadRuns).not.toHaveBeenCalled();
      expect(onShowRuns).not.toHaveBeenCalled();
      expect(setWorkflows).toHaveBeenCalledWith([draft]);
    } finally {
      runSpy.mockRestore();
      listSpy.mockRestore();
    }
  });

  it('prevents concurrent run re-entry during dirty save and aborts run if active workflow changes mid-save', async () => {
    const runSpy = vi.spyOn(workflowsApi, 'runWorkflow');
    try {
      const mountedRef = { current: true };
      const activeIdRef = { current: 'wf-1' };
      let resolveSave!: (ok: boolean) => void;
      const saveDraft = vi.fn(
        () =>
          new Promise<boolean>((resolve) => {
            resolveSave = resolve;
          })
      );
      const draft = makeWorkflow({ id: 'wf-1', name: 'Dirty Run Flow' });

      const { result } = renderHook(() =>
        useWorkflowRunMutation({
          draft,
          dirty: true,
          activeIdRef,
          mountedRef,
          isSessionActive: () => true,
          setWorkflows: vi.fn(),
          saveDraft,
          loadRuns: vi.fn().mockResolvedValue(undefined),
          setActiveRunId: vi.fn(),
          cancelRunPolling: vi.fn(),
          startRunPolling: vi.fn(),
          clearJobPollTimer: vi.fn(),
          scheduleJobPoll: vi.fn(),
          onShowRuns: vi.fn(),
        })
      );

      let firstRun!: Promise<void>;
      let secondRun!: Promise<void>;
      act(() => {
        firstRun = result.current.runCurrentWorkflow();
        secondRun = result.current.runCurrentWorkflow();
      });

      expect(saveDraft).toHaveBeenCalledTimes(1);

      activeIdRef.current = 'wf-other';
      await act(async () => {
        resolveSave(true);
        await Promise.all([firstRun, secondRun]);
      });

      expect(runSpy).not.toHaveBeenCalled();
      expect(result.current.running).toBe(false);
    } finally {
      runSpy.mockRestore();
    }
  });
});

describe('useWorkflowRuns and useWorkflowRunPolling', () => {
  afterEach(() => {
    vi.useRealTimers();
    resetToastStore();
    resetActiveJobsStore();
  });

  it('resets runs for empty wfId and handles loadRuns error vs AbortError', async () => {
    const listRunsSpy = vi.spyOn(workflowsApi, 'listWorkflowRuns');

    try {
      const activeIdRef = { current: 'wf-1' };
      const { result } = renderHook(() =>
        useWorkflowRuns({
          activeIdRef,
          isSessionActive: () => true,
          onShowRuns: vi.fn(),
          onWorkflowsRefreshed: vi.fn(),
        })
      );

      listRunsSpy.mockResolvedValueOnce([makeRunRecord()]);
      await act(async () => {
        await result.current.loadRuns('wf-1');
      });
      expect(result.current.runs).toHaveLength(1);

      // Empty wfId clears runs immediately
      await act(async () => {
        await result.current.loadRuns('');
      });
      expect(result.current.runs).toEqual([]);
      expect(result.current.loadingRuns).toBe(false);

      // Non-abort error clears runs
      listRunsSpy.mockResolvedValueOnce([makeRunRecord()]);
      await act(async () => {
        await result.current.loadRuns('wf-1');
      });
      expect(result.current.runs).toHaveLength(1);

      listRunsSpy.mockRejectedValueOnce(new Error('server down'));
      await act(async () => {
        await result.current.loadRuns('wf-1');
      });
      expect(result.current.runs).toEqual([]);

      // AbortError preserves current runs
      listRunsSpy.mockResolvedValueOnce([makeRunRecord()]);
      await act(async () => {
        await result.current.loadRuns('wf-1');
      });
      listRunsSpy.mockRejectedValueOnce(new DOMException('Aborted', 'AbortError'));
      await act(async () => {
        await result.current.loadRuns('wf-1');
      });
      expect(result.current.runs).toHaveLength(1);
    } finally {
      listRunsSpy.mockRestore();
    }
  });

  it('retries polling on missing run or transient error and notifies when post-completion workflow refresh fails', async () => {
    vi.useFakeTimers();
    const listRunsSpy = vi.spyOn(workflowsApi, 'listWorkflowRuns');
    const listWorkflowsSpy = vi.spyOn(workflowsApi, 'listWorkflows');

    try {
      const activeIdRef = { current: 'wf-1' };
      const setRuns = vi.fn();
      const setActiveRunId = vi.fn();
      const onShowRuns = vi.fn();
      const currentEpoch = getActiveJobsSessionEpoch();

      const { result } = renderHook(() =>
        useWorkflowRunPolling({
          activeIdRef,
          isSessionActive: (epoch) => epoch === currentEpoch,
          clearJobPollTimer: vi.fn(),
          abortRunsLoad: vi.fn(),
          setLoadingRuns: vi.fn(),
          setRuns,
          setActiveRunId,
          onShowRuns,
          onWorkflowsRefreshed: vi.fn(),
        })
      );

      // Attempt 0: run not yet in list -> retries
      // Attempt 1: transient network error -> retries
      // Attempt 2: run succeeded, but listWorkflows refresh fails -> error toast
      listRunsSpy
        .mockResolvedValueOnce([])
        .mockRejectedValueOnce(new Error('temporary timeout'))
        .mockResolvedValueOnce([makeRunRecord({ id: 'run-async', status: 'success' })]);
      listWorkflowsSpy.mockRejectedValueOnce(new Error('refresh list failed'));

      act(() => {
        result.current.startRunPolling('wf-1', 'Async Flow', 'run-async');
        // Calling startRunPolling again cancels the prior pending timer cleanly
        result.current.startRunPolling('wf-1', 'Async Flow', 'run-async');
      });

      await act(async () => {
        await vi.advanceTimersByTimeAsync(ASYNC_RUN_POLL_DELAYS_MS[0]);
      });
      expect(listRunsSpy).toHaveBeenCalledTimes(1);

      await act(async () => {
        await vi.advanceTimersByTimeAsync(ASYNC_RUN_POLL_DELAYS_MS[1]);
      });
      expect(listRunsSpy).toHaveBeenCalledTimes(2);

      await act(async () => {
        await vi.advanceTimersByTimeAsync(ASYNC_RUN_POLL_DELAYS_MS[2]);
      });
      expect(listRunsSpy).toHaveBeenCalledTimes(3);
      expect(setActiveRunId).toHaveBeenCalledWith('run-async');
      expect(onShowRuns).toHaveBeenCalledTimes(1);
      expect(getToasts().at(-1)).toMatchObject({ type: 'error', text: 'refresh list failed' });
    } finally {
      listRunsSpy.mockRestore();
      listWorkflowsSpy.mockRestore();
    }
  });

  it('suppresses post-completion workflow refresh error toast when polling is cancelled mid-refresh', async () => {
    vi.useFakeTimers();
    const listRunsSpy = vi.spyOn(workflowsApi, 'listWorkflowRuns');
    const listWorkflowsSpy = vi.spyOn(workflowsApi, 'listWorkflows');

    try {
      let rejectRefresh!: (err: Error) => void;
      listRunsSpy.mockResolvedValueOnce([makeRunRecord({ id: 'run-done', status: 'success' })]);
      listWorkflowsSpy.mockImplementationOnce(
        () =>
          new Promise((_, reject) => {
            rejectRefresh = reject;
          })
      );

      const activeIdRef = { current: 'wf-1' };
      const currentEpoch = getActiveJobsSessionEpoch();
      const { result } = renderHook(() =>
        useWorkflowRunPolling({
          activeIdRef,
          isSessionActive: (epoch) => epoch === currentEpoch,
          clearJobPollTimer: vi.fn(),
          abortRunsLoad: vi.fn(),
          setLoadingRuns: vi.fn(),
          setRuns: vi.fn(),
          setActiveRunId: vi.fn(),
          onShowRuns: vi.fn(),
          onWorkflowsRefreshed: vi.fn(),
        })
      );

      act(() => {
        result.current.startRunPolling('wf-1', 'Cancel Flow', 'run-done');
      });

      await act(async () => {
        await vi.advanceTimersByTimeAsync(ASYNC_RUN_POLL_DELAYS_MS[0]);
      });
      expect(listWorkflowsSpy).toHaveBeenCalledTimes(1);
      const toastCountBeforeCancel = getToasts().length;

      act(() => {
        result.current.cancelRunPolling();
      });
      await act(async () => {
        rejectRefresh(new Error('late refresh failure'));
        await Promise.resolve();
      });
      expect(getToasts()).toHaveLength(toastCountBeforeCancel);
    } finally {
      listRunsSpy.mockRestore();
      listWorkflowsSpy.mockRestore();
    }
  });
});
