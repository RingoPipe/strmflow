import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useJobPollTrigger } from './useJobPollTrigger';

describe('useJobPollTrigger', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it('invokes callback immediately on triggerNow and zero/negative/empty schedulePoll delays', () => {
    const onPoll = vi.fn();
    const { result } = renderHook(() => useJobPollTrigger(onPoll));

    act(() => {
      result.current.triggerNow();
    });
    expect(onPoll).toHaveBeenCalledTimes(1);

    act(() => {
      result.current.schedulePoll();
    });
    expect(onPoll).toHaveBeenCalledTimes(2);

    act(() => {
      result.current.schedulePoll(0, -50);
    });
    expect(onPoll).toHaveBeenCalledTimes(4);
  });

  it('schedules multiple delayed polls and invokes the latest callback reference', () => {
    const firstCallback = vi.fn();
    const secondCallback = vi.fn();
    const { result, rerender } = renderHook(({ cb }) => useJobPollTrigger(cb), {
      initialProps: { cb: firstCallback },
    });

    act(() => {
      result.current.schedulePoll(100, 350);
    });

    // Update callback before timers fire
    rerender({ cb: secondCallback });

    act(() => {
      vi.advanceTimersByTime(99);
    });
    expect(firstCallback).not.toHaveBeenCalled();
    expect(secondCallback).not.toHaveBeenCalled();

    act(() => {
      vi.advanceTimersByTime(1);
    });
    expect(secondCallback).toHaveBeenCalledTimes(1);

    act(() => {
      vi.advanceTimersByTime(250);
    });
    expect(secondCallback).toHaveBeenCalledTimes(2);
    expect(firstCallback).not.toHaveBeenCalled();
  });

  it('cancels pending timers via clearPendingPolls and on unmount', () => {
    const onPoll = vi.fn();
    const { result, unmount } = renderHook(() => useJobPollTrigger(onPoll));

    act(() => {
      result.current.schedulePoll(200, 500);
      result.current.clearPendingPolls();
    });

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(onPoll).not.toHaveBeenCalled();

    // Schedule again and unmount before firing
    act(() => {
      result.current.schedulePoll(300);
    });
    unmount();

    act(() => {
      vi.advanceTimersByTime(1000);
    });
    expect(onPoll).not.toHaveBeenCalled();
  });
});
