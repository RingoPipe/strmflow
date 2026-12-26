import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { useJobElapsed } from './useJobElapsed';

describe('useJobElapsed', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('increments elapsed seconds every second while running and pauses when job is paused', () => {
    vi.useFakeTimers();
    const baseTime = new Date('2026-06-01T00:00:10Z').getTime();
    vi.setSystemTime(baseTime);

    const { result, rerender } = renderHook(
      ({ state }) =>
        useJobElapsed({ state, elapsed_seconds: 10, started_at: '2026-06-01T00:00:00Z' }, baseTime),
      { initialProps: { state: 'running' } }
    );

    expect(result.current).toBe(10);

    act(() => {
      vi.advanceTimersByTime(3000);
    });
    expect(result.current).toBe(13);

    rerender({ state: 'paused' });
    expect(result.current).toBe(10);

    act(() => {
      vi.advanceTimersByTime(5000);
    });
    expect(result.current).toBe(10);
  });

  it('syncs elapsed seconds immediately when resuming from paused and clears interval on unmount', () => {
    vi.useFakeTimers();
    const baseTime = new Date('2026-06-01T00:00:10Z').getTime();
    vi.setSystemTime(baseTime);

    const { result, rerender, unmount } = renderHook(
      ({ state, fetchedAt }: { state: string; fetchedAt: number }) =>
        useJobElapsed(
          { state, elapsed_seconds: 10, started_at: '2026-06-01T00:00:00Z' },
          fetchedAt
        ),
      { initialProps: { state: 'paused', fetchedAt: baseTime } }
    );

    expect(result.current).toBe(10);
    expect(vi.getTimerCount()).toBe(0);

    // Advance system clock while paused, then resume with an earlier fetchedAt
    vi.setSystemTime(baseTime + 4000);
    rerender({ state: 'running', fetchedAt: baseTime + 2000 });
    expect(result.current).toBe(12);
    expect(vi.getTimerCount()).toBe(1);

    unmount();
    expect(vi.getTimerCount()).toBe(0);
  });
});
