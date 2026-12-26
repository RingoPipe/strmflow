import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { getToasts, resetToastStore } from '../../../stores/toastStore';
import { installFetchRouter, jsonResponse, makeWorkflow } from '../../../test/fixtures';
import type { WorkflowDefinition } from '../../../types/workflows';
import { useWorkflowListLoader } from './useWorkflowListLoader';

describe('useWorkflowListLoader', () => {
  beforeEach(() => {
    resetToastStore();
  });

  it('loads workflows, selects preferred workflow, and triggers history and runs reset', async () => {
    const wf1 = makeWorkflow({ id: 'wf-1', name: 'Flow One' });
    const wf2 = makeWorkflow({ id: 'wf-2', name: 'Flow Two' });
    installFetchRouter({
      'GET /api/workflows': () => [wf1, wf2],
    });

    const activeIdRef = { current: '' };
    const setActiveId = vi.fn();
    const setWorkflows = vi.fn();
    const resetHistory = vi.fn();
    const loadRuns = vi.fn(async () => {});
    const resetRuns = vi.fn();

    const { result } = renderHook(() =>
      useWorkflowListLoader({
        activeId: '',
        activeIdRef,
        setActiveId,
        setWorkflows,
        resetHistory,
        loadRuns,
        resetRuns,
      })
    );

    expect(result.current.loadingWorkflows).toBe(true);

    await act(async () => {
      await result.current.loadWorkflows('wf-2');
    });

    expect(result.current.loadingWorkflows).toBe(false);
    expect(setWorkflows).toHaveBeenCalledWith([wf1, wf2]);
    expect(activeIdRef.current).toBe('wf-2');
    expect(setActiveId).toHaveBeenCalledWith('wf-2');
    expect(resetHistory).toHaveBeenCalledWith(wf2);
    expect(loadRuns).toHaveBeenCalledWith('wf-2');
    expect(resetRuns).not.toHaveBeenCalled();
  });

  it('clears active selection and resets history and runs when workflow list is empty', async () => {
    installFetchRouter({
      'GET /api/workflows': () => [],
    });

    const activeIdRef = { current: 'wf-old' };
    const setActiveId = vi.fn();
    const setWorkflows = vi.fn();
    const resetHistory = vi.fn();
    const loadRuns = vi.fn(async () => {});
    const resetRuns = vi.fn();

    const { result } = renderHook(() =>
      useWorkflowListLoader({
        activeId: 'wf-old',
        activeIdRef,
        setActiveId,
        setWorkflows,
        resetHistory,
        loadRuns,
        resetRuns,
      })
    );

    await act(async () => {
      await result.current.loadWorkflows();
    });

    expect(result.current.loadingWorkflows).toBe(false);
    expect(activeIdRef.current).toBe('');
    expect(setActiveId).toHaveBeenCalledWith('');
    expect(resetHistory).toHaveBeenCalledWith(null);
    expect(resetRuns).toHaveBeenCalledTimes(1);
    expect(loadRuns).not.toHaveBeenCalled();
  });

  it('notifies error toast on non-abort failure and ignores superseded aborted loads', async () => {
    let callCount = 0;
    let resolveFirst!: (list: WorkflowDefinition[]) => void;
    const wfFresh = makeWorkflow({ id: 'wf-fresh', name: 'Fresh' });

    installFetchRouter({
      'GET /api/workflows': () => {
        callCount += 1;
        if (callCount === 1) {
          return new Promise<WorkflowDefinition[]>((resolve) => {
            resolveFirst = resolve;
          });
        }
        if (callCount === 2) {
          return [wfFresh];
        }
        return jsonResponse({ error: 'load failed' }, 500);
      },
    });

    const activeIdRef = { current: '' };
    const setActiveId = vi.fn();
    const setWorkflows = vi.fn();
    const resetHistory = vi.fn();
    const loadRuns = vi.fn(async () => {});
    const resetRuns = vi.fn();

    const { result } = renderHook(() =>
      useWorkflowListLoader({
        activeId: '',
        activeIdRef,
        setActiveId,
        setWorkflows,
        resetHistory,
        loadRuns,
        resetRuns,
      })
    );

    let firstPromise!: Promise<void>;
    act(() => {
      firstPromise = result.current.loadWorkflows();
    });

    await act(async () => {
      await result.current.loadWorkflows();
    });

    await act(async () => {
      resolveFirst([makeWorkflow({ id: 'wf-stale', name: 'Stale' })]);
      await firstPromise;
    });

    expect(activeIdRef.current).toBe('wf-fresh');
    expect(setWorkflows).toHaveBeenCalledTimes(1);

    await act(async () => {
      await result.current.loadWorkflows();
    });

    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: expect.stringContaining('load failed') })
    );
  });

  it('suppresses non-abort error toasts after abortWorkflowsLoad and reads latest activeIdRef without changing loadWorkflows identity', async () => {
    let rejectPending!: (err: Error) => void;
    const wf1 = makeWorkflow({ id: 'wf-1', name: 'One' });
    const wf2 = makeWorkflow({ id: 'wf-2', name: 'Two' });
    let callCount = 0;

    installFetchRouter({
      'GET /api/workflows': () => {
        callCount += 1;
        if (callCount === 1) {
          return new Promise<WorkflowDefinition[]>((_, reject) => {
            rejectPending = reject;
          });
        }
        return [wf1, wf2];
      },
    });

    const activeIdRef = { current: 'wf-1' };
    const setActiveId = vi.fn();
    const setWorkflows = vi.fn();
    const resetHistory = vi.fn();
    const loadRuns = vi.fn(async () => {});
    const resetRuns = vi.fn();

    const { result, rerender } = renderHook(
      ({ activeId }) =>
        useWorkflowListLoader({
          activeId,
          activeIdRef,
          setActiveId,
          setWorkflows,
          resetHistory,
          loadRuns,
          resetRuns,
        }),
      { initialProps: { activeId: 'wf-1' } }
    );

    const firstLoaderRef = result.current.loadWorkflows;
    activeIdRef.current = 'wf-2';
    rerender({ activeId: 'wf-2' });
    expect(result.current.loadWorkflows).toBe(firstLoaderRef);

    let abortedLoad!: Promise<void>;
    act(() => {
      abortedLoad = result.current.loadWorkflows();
    });
    act(() => {
      result.current.abortWorkflowsLoad();
    });
    await act(async () => {
      rejectPending(new Error('late network error after abort'));
      await abortedLoad;
    });
    expect(getToasts()).toHaveLength(0);
    expect(result.current.loadingWorkflows).toBe(true);

    // Subsequent load uses activeIdRef.current ('wf-2')
    await act(async () => {
      await result.current.loadWorkflows();
    });
    expect(result.current.loadingWorkflows).toBe(false);
    expect(setActiveId).toHaveBeenCalledWith('wf-2');
    expect(resetHistory).toHaveBeenCalledWith(wf2);
  });
});
