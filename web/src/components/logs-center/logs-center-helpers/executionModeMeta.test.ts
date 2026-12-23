import { describe, expect, it } from 'vitest';
import {
  EXECUTION_MODE_BADGE_MAP,
  EXECUTION_MODE_FILTER_OPTIONS,
  getExecutionModeLabel,
} from './executionModeMeta';

describe('executionModeMeta', () => {
  it('returns localized labels for known execution modes and falls back to raw mode', () => {
    expect(getExecutionModeLabel('RealtimeWebhook')).toBe(
      EXECUTION_MODE_BADGE_MAP.RealtimeWebhook.label
    );
    expect(getExecutionModeLabel('CustomFutureMode')).toBe('CustomFutureMode');
    expect(EXECUTION_MODE_FILTER_OPTIONS.length).toBeGreaterThan(0);
  });
});
