import { describe, expect, it } from 'vitest';
import {
  computeResumedToast,
  createToastMessage,
  evictOverflowToasts,
  findDuplicateErrorToast,
  getDefaultDurationMs,
  hasPositiveDuration,
  resolveDurationMs,
  resolvePersistent,
} from './queue';
import { TOAST_AUTO_DISMISS_MS, TOAST_ERROR_AUTO_DISMISS_MS, TOAST_RESUME_MIN_MS } from './types';

describe('toast queue helpers', () => {
  it('resolves default duration, positive override checks, and persistence policy', () => {
    expect(getDefaultDurationMs('info')).toBe(TOAST_AUTO_DISMISS_MS);
    expect(getDefaultDurationMs('success')).toBe(TOAST_AUTO_DISMISS_MS);
    expect(getDefaultDurationMs('error')).toBe(TOAST_ERROR_AUTO_DISMISS_MS);

    expect(hasPositiveDuration(undefined)).toBe(false);
    expect(hasPositiveDuration({ durationMs: 0 })).toBe(false);
    expect(hasPositiveDuration({ durationMs: -100 })).toBe(false);
    expect(hasPositiveDuration({ durationMs: Number.NaN })).toBe(false);
    expect(hasPositiveDuration({ durationMs: 1500 })).toBe(true);

    expect(resolvePersistent('info')).toBe(false);
    expect(resolvePersistent('success', { persistent: true })).toBe(true);
    expect(resolvePersistent('error')).toBe(true);
    expect(resolvePersistent('error', { durationMs: 2500 })).toBe(false);
    expect(resolvePersistent('error', { persistent: false })).toBe(false);
    expect(resolvePersistent('error', { durationMs: 2500, persistent: true })).toBe(true);

    expect(resolveDurationMs('info')).toBe(TOAST_AUTO_DISMISS_MS);
    expect(resolveDurationMs('error')).toBe(TOAST_ERROR_AUTO_DISMISS_MS);
    expect(resolveDurationMs('info', { durationMs: 1500 })).toBe(1500);
    expect(resolveDurationMs('error', { durationMs: 0 })).toBe(TOAST_ERROR_AUTO_DISMISS_MS);
  });

  it('finds active duplicate error toasts while ignoring closing or non-error toasts', () => {
    const closingError = {
      ...createToastMessage(1, 'error', '连接超时', true, TOAST_ERROR_AUTO_DISMISS_MS),
      closing: true,
    };
    const infoSameText = createToastMessage(2, 'info', '连接超时', false, TOAST_AUTO_DISMISS_MS);
    const activeError = createToastMessage(
      3,
      'error',
      '连接超时',
      true,
      TOAST_ERROR_AUTO_DISMISS_MS
    );

    expect(findDuplicateErrorToast([closingError, infoSameText], '连接超时')).toBeUndefined();
    expect(findDuplicateErrorToast([closingError, infoSameText, activeError], '连接超时')).toEqual(
      activeError
    );
  });

  it('evicts oldest non-error toasts before falling back to FIFO error eviction', () => {
    const err1 = createToastMessage(1, 'error', 'E1', true, TOAST_ERROR_AUTO_DISMISS_MS);
    const info2 = createToastMessage(2, 'info', 'I2', false, TOAST_AUTO_DISMISS_MS);
    const success3 = createToastMessage(3, 'success', 'S3', false, TOAST_AUTO_DISMISS_MS);
    const info4 = createToastMessage(4, 'info', 'I4', false, TOAST_AUTO_DISMISS_MS);

    const mixedResult = evictOverflowToasts([err1, info2, success3, info4], 4);
    expect(mixedResult.evictedIds).toEqual([2]);
    expect(mixedResult.retained.map((t) => t.id)).toEqual([1, 3, 4]);

    const errorsOnly = [
      err1,
      createToastMessage(5, 'error', 'E2', true, TOAST_ERROR_AUTO_DISMISS_MS),
      createToastMessage(6, 'error', 'E3', true, TOAST_ERROR_AUTO_DISMISS_MS),
      createToastMessage(7, 'error', 'E4', true, TOAST_ERROR_AUTO_DISMISS_MS),
    ];
    const errorOnlyResult = evictOverflowToasts(errorsOnly, 4);
    expect(errorOnlyResult.evictedIds).toEqual([1]);
    expect(errorOnlyResult.retained.map((t) => t.id)).toEqual([5, 6, 7]);
  });

  it('computes resumed toast state with and without extending to the minimum resume floor', () => {
    const longRemaining = {
      ...createToastMessage(1, 'error', 'E', false, TOAST_ERROR_AUTO_DISMISS_MS),
      paused: true,
      remainingMs: 5000,
    };
    const withoutExtension = computeResumedToast(longRemaining);
    expect(withoutExtension.nextRemainingMs).toBe(5000);
    expect(withoutExtension.nextToast.paused).toBe(false);
    expect(withoutExtension.nextToast.segmentDurationMs).toBe(TOAST_ERROR_AUTO_DISMISS_MS);
    expect(withoutExtension.nextToast.progressFrom).toBe(1);
    expect(withoutExtension.nextToast.timerRunId).toBe(0);

    const shortRemaining = {
      ...createToastMessage(2, 'error', 'E', false, TOAST_ERROR_AUTO_DISMISS_MS),
      paused: true,
      remainingMs: 400,
    };
    const withExtension = computeResumedToast(shortRemaining);
    expect(withExtension.nextRemainingMs).toBe(TOAST_RESUME_MIN_MS);
    expect(withExtension.nextToast.paused).toBe(false);
    expect(withExtension.nextToast.segmentDurationMs).toBe(TOAST_RESUME_MIN_MS);
    expect(withExtension.nextToast.progressFrom).toBe(
      Math.min(1, TOAST_RESUME_MIN_MS / TOAST_ERROR_AUTO_DISMISS_MS)
    );
    expect(withExtension.nextToast.timerRunId).toBe(1);
  });

  it('terminates safely when evictOverflowToasts receives non-positive or non-finite maxToasts', () => {
    const info1 = createToastMessage(1, 'info', 'I1', false, TOAST_AUTO_DISMISS_MS);
    const info2 = createToastMessage(2, 'info', 'I2', false, TOAST_AUTO_DISMISS_MS);

    expect(evictOverflowToasts([], 0)).toEqual({ retained: [], evictedIds: [] });
    expect(evictOverflowToasts([info1, info2], 0)).toEqual({
      retained: [],
      evictedIds: [1, 2],
    });
    expect(evictOverflowToasts([info1], Number.NaN)).toEqual({
      retained: [info1],
      evictedIds: [],
    });
  });
});
