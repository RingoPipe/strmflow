import { describe, expect, it } from 'vitest';
import {
  getStatusRegionClasses,
  getToastProgressStyle,
  TOAST_VARIANT_STYLES,
} from './toastAppearance';

describe('toastAppearance', () => {
  it('defines distinct container, icon, badge, and progress classes for each toast type', () => {
    expect(TOAST_VARIANT_STYLES.error.container).toContain('border-border-danger');
    expect(TOAST_VARIANT_STYLES.success.container).toContain('border-border-success');
    expect(TOAST_VARIANT_STYLES.info.container).toContain('border-border-default');
  });

  it('computes countdown progress CSS properties for running, paused, and closing states', () => {
    expect(
      getToastProgressStyle({
        segmentDurationMs: 4000,
        paused: false,
        closing: false,
        progressFrom: 1,
      })
    ).toEqual({
      animationDuration: '4000ms',
      animationPlayState: 'running',
      '--toast-progress-from': '1',
    });

    expect(
      getToastProgressStyle({
        segmentDurationMs: 2500,
        paused: true,
        closing: false,
        progressFrom: 0.4,
      })
    ).toEqual({
      animationDuration: '2500ms',
      animationPlayState: 'paused',
      '--toast-progress-from': '0.4',
    });

    expect(
      getToastProgressStyle({
        segmentDurationMs: 2500,
        paused: false,
        closing: true,
        progressFrom: 0.2,
      })
    ).toEqual({
      animationDuration: '2500ms',
      animationPlayState: 'paused',
      '--toast-progress-from': '0.2',
    });
  });

  it('adds top margin to status region only when both error and polite toasts exist', () => {
    expect(getStatusRegionClasses(0, 0)).toBe('');
    expect(getStatusRegionClasses(2, 0)).toBe('');
    expect(getStatusRegionClasses(0, 1)).toBe('flex flex-col gap-2');
    expect(getStatusRegionClasses(1, 2)).toBe('mt-2 flex flex-col gap-2');
  });
});
