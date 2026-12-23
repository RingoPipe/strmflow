import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
  clearAllToastTimers,
  clearAutoDismissTimer,
  clearToastTimers,
  getElapsedSinceStart,
  getPendingToastTimerCount,
  scheduleAutoDismissTimer,
  scheduleCloseTimer,
} from './timers';

describe('toast timer registry', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    clearAllToastTimers();
  });

  afterEach(() => {
    clearAllToastTimers();
    vi.useRealTimers();
  });

  it('tracks elapsed time and fires auto-dismiss callbacks once', () => {
    const onExpire = vi.fn();
    scheduleAutoDismissTimer(1, 2000, onExpire);

    expect(getPendingToastTimerCount()).toBe(1);
    vi.advanceTimersByTime(750);
    expect(getElapsedSinceStart(1)).toBe(750);
    expect(getElapsedSinceStart(999)).toBe(0);

    vi.advanceTimersByTime(1250);
    expect(onExpire).toHaveBeenCalledTimes(1);
    expect(onExpire).toHaveBeenCalledWith(1);
    expect(getPendingToastTimerCount()).toBe(0);
    expect(getElapsedSinceStart(1)).toBe(0);
  });

  it('keeps close timer scheduling idempotent and supports targeted or global clearing', () => {
    const onCompleteA = vi.fn();
    const onCompleteB = vi.fn();

    scheduleCloseTimer(1, 200, onCompleteA);
    scheduleCloseTimer(1, 200, onCompleteB);
    expect(getPendingToastTimerCount()).toBe(1);

    vi.advanceTimersByTime(200);
    expect(onCompleteA).toHaveBeenCalledTimes(1);
    expect(onCompleteB).not.toHaveBeenCalled();
    expect(getPendingToastTimerCount()).toBe(0);

    const onExpire = vi.fn();
    scheduleAutoDismissTimer(2, 1000, onExpire);
    scheduleCloseTimer(2, 200, onCompleteA);
    expect(getPendingToastTimerCount()).toBe(2);

    clearAutoDismissTimer(2);
    expect(getPendingToastTimerCount()).toBe(1);

    clearToastTimers(2);
    expect(getPendingToastTimerCount()).toBe(0);

    scheduleAutoDismissTimer(3, 1000, onExpire);
    scheduleCloseTimer(4, 200, onCompleteA);
    expect(getPendingToastTimerCount()).toBe(2);

    clearAllToastTimers();
    expect(getPendingToastTimerCount()).toBe(0);
    expect(vi.getTimerCount()).toBe(0);
  });
});
