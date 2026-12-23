import React from 'react';
import { act, renderHook, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { resetActiveJobsStore } from '../../../stores/activeJobsStore';
import { makeWorkflow } from '../../../test/fixtures';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import { useWorkflowSelection } from './useWorkflowSelection';

function wrapper({ children }: { children: React.ReactNode }) {
  return <ConfirmProvider>{children}</ConfirmProvider>;
}

describe('useWorkflowSelection', () => {
  it('switches immediately when draft is clean', async () => {
    const wf = makeWorkflow({ id: 'wf-2', name: 'Clean Target' });
    const activeIdRef = { current: 'wf-1' };
    const setActiveId = vi.fn();
    const resetHistory = vi.fn();
    const resetRuns = vi.fn();
    const cancelRunPolling = vi.fn();
    const loadRuns = vi.fn(async () => {});
    const onResetSelection = vi.fn();

    const { result } = renderHook(
      () =>
        useWorkflowSelection({
          dirty: false,
          activeIdRef,
          isSessionActive: () => true,
          setActiveId,
          resetHistory,
          resetRuns,
          cancelRunPolling,
          loadRuns,
          onResetSelection,
        }),
      { wrapper }
    );

    await act(async () => {
      await result.current.selectWorkflow(wf);
    });

    expect(cancelRunPolling).toHaveBeenCalledTimes(1);
    expect(activeIdRef.current).toBe('wf-2');
    expect(setActiveId).toHaveBeenCalledWith('wf-2');
    expect(resetHistory).toHaveBeenCalledWith(wf);
    expect(resetRuns).toHaveBeenCalledTimes(1);
    expect(onResetSelection).toHaveBeenCalledTimes(1);
    expect(loadRuns).toHaveBeenCalledWith('wf-2');
  });

  it('guards dirty switching with confirmation dialog and suppresses switch if session becomes stale', async () => {
    const user = userEvent.setup();
    const wf = makeWorkflow({ id: 'wf-3', name: 'Dirty Target' });
    const activeIdRef = { current: 'wf-1' };
    const setActiveId = vi.fn();
    const resetHistory = vi.fn();
    const resetRuns = vi.fn();
    const cancelRunPolling = vi.fn();
    const loadRuns = vi.fn(async () => {});
    const onResetSelection = vi.fn();
    let sessionValid = true;

    const { result } = renderHook(
      () =>
        useWorkflowSelection({
          dirty: true,
          activeIdRef,
          isSessionActive: () => sessionValid,
          setActiveId,
          resetHistory,
          resetRuns,
          cancelRunPolling,
          loadRuns,
          onResetSelection,
        }),
      { wrapper }
    );

    let cancelPromise!: Promise<void>;
    act(() => {
      cancelPromise = result.current.selectWorkflow(wf);
    });
    await user.click(await screen.findByRole('button', { name: '取消' }));
    await act(async () => {
      await cancelPromise;
    });

    expect(setActiveId).not.toHaveBeenCalled();

    let stalePromise!: Promise<void>;
    act(() => {
      stalePromise = result.current.selectWorkflow(wf);
    });
    sessionValid = false;
    resetActiveJobsStore();
    await user.click(await screen.findByRole('button', { name: '放弃修改并切换' }));
    await act(async () => {
      await stalePromise;
    });

    expect(setActiveId).not.toHaveBeenCalled();
    expect(cancelRunPolling).not.toHaveBeenCalled();
  });
});
