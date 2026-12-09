import { act, render } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useVisibilityPolling, type UseVisibilityPollingOptions } from './useVisibilityPolling';

function setVisibilityState(state: 'visible' | 'hidden') {
  Object.defineProperty(document, 'visibilityState', {
    value: state,
    configurable: true,
    writable: true,
  });
  document.dispatchEvent(new Event('visibilitychange'));
}

function PollingHarness(props: UseVisibilityPollingOptions) {
  useVisibilityPolling(props);
  return null;
}

describe('useVisibilityPolling', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    setVisibilityState('visible');
  });

  afterEach(() => {
    setVisibilityState('visible');
    vi.useRealTimers();
  });

  it('pauses ticks in hidden tabs, aborts in-flight requests on hide, and refreshes once on restore', async () => {
    const signals: AbortSignal[] = [];
    let resolvePending: () => void = () => {};
    const onPoll = vi.fn((signal: AbortSignal) => {
      signals.push(signal);
      if (signals.length === 1) {
        return new Promise<void>((resolve) => {
          resolvePending = resolve;
        });
      }
      return Promise.resolve();
    });

    render(<PollingHarness intervalMs={5000} immediate onPoll={onPoll} />);

    // Immediate poll started and is in-flight
    expect(onPoll).toHaveBeenCalledTimes(1);
    expect(signals[0].aborted).toBe(false);

    // Hiding tab aborts the in-flight request and suppresses scheduled ticks
    act(() => {
      setVisibilityState('hidden');
    });
    expect(signals[0].aborted).toBe(true);
    resolvePending();

    await act(async () => {
      await vi.advanceTimersByTimeAsync(20000);
    });
    expect(onPoll).toHaveBeenCalledTimes(1);

    // Restoring visibility triggers one immediate refresh and resumes interval
    await act(async () => {
      setVisibilityState('visible');
      await Promise.resolve();
    });
    expect(onPoll).toHaveBeenCalledTimes(2);
    expect(signals[1].aborted).toBe(false);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(onPoll).toHaveBeenCalledTimes(3);
  });

  it('aborts in-flight requests and clears timers on unmount', () => {
    const signals: AbortSignal[] = [];
    const onPoll = vi.fn((signal: AbortSignal) => {
      signals.push(signal);
      return new Promise<void>(() => {});
    });

    const { unmount } = render(<PollingHarness intervalMs={5000} immediate onPoll={onPoll} />);

    expect(onPoll).toHaveBeenCalledTimes(1);
    expect(signals[0].aborted).toBe(false);

    unmount();

    expect(signals[0].aborted).toBe(true);
    expect(vi.getTimerCount()).toBe(0);
  });
});
