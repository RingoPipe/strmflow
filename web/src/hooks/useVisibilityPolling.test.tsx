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

  it('supports immediate=false, dynamic intervalMs with negative clamp, and enabled toggling', async () => {
    let dynamicDelay = -50;
    const onPoll = vi.fn(() => {
      dynamicDelay = 3000;
    });

    const { rerender } = render(
      <PollingHarness
        enabled={true}
        intervalMs={() => dynamicDelay}
        immediate={false}
        onPoll={onPoll}
      />
    );

    // immediate=false does not fire synchronously
    expect(onPoll).toHaveBeenCalledTimes(0);

    // Negative interval clamps to 0ms
    await act(async () => {
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(onPoll).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(2999);
    });
    expect(onPoll).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(1);
    });
    expect(onPoll).toHaveBeenCalledTimes(2);

    // Disabling clears pending timer and stops polling
    rerender(
      <PollingHarness
        enabled={false}
        intervalMs={() => dynamicDelay}
        immediate={false}
        onPoll={onPoll}
      />
    );
    expect(vi.getTimerCount()).toBe(0);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(10000);
    });
    expect(onPoll).toHaveBeenCalledTimes(2);
  });

  it('recovers and reschedules after synchronous throws and rejected promises, and exposes trigger/abort', async () => {
    let callCount = 0;
    const onPoll = vi.fn((signal: AbortSignal) => {
      callCount += 1;
      if (callCount === 1) {
        throw new Error('sync poll failure');
      }
      if (callCount === 2) {
        return Promise.reject(new Error('async poll failure'));
      }
      if (callCount === 3) {
        return new Promise<void>(() => {
          void signal;
        });
      }
      return undefined;
    });

    let handle!: { trigger: () => void; abort: () => void };
    function HandleHarness(props: UseVisibilityPollingOptions) {
      handle = useVisibilityPolling(props);
      return null;
    }

    const { rerender } = render(
      <HandleHarness enabled={true} intervalMs={1000} immediate={true} onPoll={onPoll} />
    );

    // Call 1 threw synchronously and still scheduled the next tick
    expect(onPoll).toHaveBeenCalledTimes(1);

    // Call 2 rejects asynchronously and still reschedules
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
      await Promise.resolve();
    });
    expect(onPoll).toHaveBeenCalledTimes(2);

    // Call 3 stays pending until aborted manually
    await act(async () => {
      await vi.advanceTimersByTimeAsync(1000);
    });
    expect(onPoll).toHaveBeenCalledTimes(3);

    act(() => {
      handle.abort();
    });

    // Manual trigger runs immediately while enabled and visible
    act(() => {
      handle.trigger();
    });
    expect(onPoll).toHaveBeenCalledTimes(4);

    // Manual trigger is ignored while disabled
    rerender(<HandleHarness enabled={false} intervalMs={1000} immediate={false} onPoll={onPoll} />);
    act(() => {
      handle.trigger();
    });
    expect(onPoll).toHaveBeenCalledTimes(4);
  });

  it('defers polling when enabled while hidden, ignores manual trigger while hidden, and polls once visible', async () => {
    setVisibilityState('hidden');
    const onPoll = vi.fn();

    let handle!: { trigger: () => void; abort: () => void };
    function HandleHarness(props: UseVisibilityPollingOptions) {
      handle = useVisibilityPolling(props);
      return null;
    }

    render(<HandleHarness enabled={true} intervalMs={2000} immediate={true} onPoll={onPoll} />);
    expect(onPoll).toHaveBeenCalledTimes(0);
    expect(vi.getTimerCount()).toBe(0);

    act(() => {
      handle.trigger();
    });
    expect(onPoll).toHaveBeenCalledTimes(0);

    await act(async () => {
      setVisibilityState('visible');
      await Promise.resolve();
    });
    expect(onPoll).toHaveBeenCalledTimes(1);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(2000);
    });
    expect(onPoll).toHaveBeenCalledTimes(2);
  });

  it('does not schedule spin-loop timers when intervalMs is non-finite or throws', async () => {
    const onPoll = vi.fn();

    const nanHarness = render(
      <PollingHarness enabled={true} intervalMs={Number.NaN} immediate={false} onPoll={onPoll} />
    );
    expect(vi.getTimerCount()).toBe(0);
    nanHarness.unmount();

    const infinityHarness = render(
      <PollingHarness
        enabled={true}
        intervalMs={Number.POSITIVE_INFINITY}
        immediate={false}
        onPoll={onPoll}
      />
    );
    expect(vi.getTimerCount()).toBe(0);
    infinityHarness.unmount();

    const throwingInterval = vi.fn(() => {
      throw new Error('interval calculation failed');
    });
    const throwingHarness = render(
      <PollingHarness
        enabled={true}
        intervalMs={throwingInterval}
        immediate={false}
        onPoll={onPoll}
      />
    );
    expect(throwingInterval).toHaveBeenCalledTimes(1);
    expect(vi.getTimerCount()).toBe(0);

    await act(async () => {
      await vi.advanceTimersByTimeAsync(5000);
    });
    expect(onPoll).not.toHaveBeenCalled();
    throwingHarness.unmount();
  });
});
