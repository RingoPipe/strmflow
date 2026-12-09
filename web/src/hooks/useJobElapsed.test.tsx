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
        useJobElapsed(
          { state, elapsed_seconds: 10, started_at: '2026-06-01T00:00:00Z' },
          baseTime
        ),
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
});
