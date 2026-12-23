import { act, renderHook } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_MODAL_LOAD_ERROR_MESSAGE, formatModalLoadError } from './lazyModalSlotHelpers';
import { useDelayedVisibility } from './useDelayedVisibility';

describe('formatModalLoadError', () => {
  it('returns the error message for Error instances and falls back when empty', () => {
    expect(formatModalLoadError(new Error('Chunk timeout'))).toBe('Chunk timeout');
    expect(formatModalLoadError(new Error(''))).toBe(DEFAULT_MODAL_LOAD_ERROR_MESSAGE);
  });

  it('stringifies non-Error values and falls back for falsy values', () => {
    expect(formatModalLoadError('Network down')).toBe('Network down');
    expect(formatModalLoadError('')).toBe(DEFAULT_MODAL_LOAD_ERROR_MESSAGE);
    expect(formatModalLoadError(null)).toBe(DEFAULT_MODAL_LOAD_ERROR_MESSAGE);
  });
});

describe('useDelayedVisibility', () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it('becomes visible immediately when delayMs is zero or negative', () => {
    const { result, rerender } = renderHook(
      ({ open, delayMs }) => useDelayedVisibility(open, delayMs),
      { initialProps: { open: true, delayMs: 0 } }
    );

    expect(result.current).toBe(true);

    rerender({ open: false, delayMs: 0 });
    expect(result.current).toBe(false);
  });

  it('waits for delayMs before becoming visible and cancels timer if closed early', () => {
    vi.useFakeTimers();
    const { result, rerender } = renderHook(
      ({ open, delayMs }) => useDelayedVisibility(open, delayMs),
      { initialProps: { open: true, delayMs: 150 } }
    );

    expect(result.current).toBe(false);

    act(() => {
      vi.advanceTimersByTime(100);
    });
    expect(result.current).toBe(false);

    rerender({ open: false, delayMs: 150 });
    act(() => {
      vi.advanceTimersByTime(200);
    });
    expect(result.current).toBe(false);

    rerender({ open: true, delayMs: 150 });
    act(() => {
      vi.advanceTimersByTime(150);
    });
    expect(result.current).toBe(true);
  });
});
