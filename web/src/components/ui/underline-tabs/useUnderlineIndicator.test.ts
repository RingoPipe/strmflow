import { describe, expect, it } from 'vitest';
import {
  DEFAULT_TAB_ERROR_LABEL,
  resolvePanelId,
  resolveTabErrorLabel,
  resolveTabId,
} from './types';
import { computeHorizontalScrollTarget, measureIndicatorGeometry } from './useUnderlineIndicator';

describe('underline-tabs helpers', () => {
  it('resolves deterministic tab and panel IDs', () => {
    expect(resolveTabId('cfg', 'general')).toBe('cfg-tab-general');
    expect(resolvePanelId('cfg', { key: 'general', label: 'General' })).toBe('cfg-panel-general');
    expect(
      resolvePanelId('cfg', { key: 'general', label: 'General', panelId: 'custom-panel' })
    ).toBe('custom-panel');
  });

  it('resolves error labels with whitespace fallback', () => {
    expect(resolveTabErrorLabel(undefined)).toBe(DEFAULT_TAB_ERROR_LABEL);
    expect(resolveTabErrorLabel('   ')).toBe(DEFAULT_TAB_ERROR_LABEL);
    expect(resolveTabErrorLabel(' 缺少必填项 ')).toBe('缺少必填项');
  });

  it('measures indicator geometry only when list and active trigger have positive width', () => {
    const listEl = document.createElement('div');
    const activeEl = document.createElement('button');

    expect(measureIndicatorGeometry(null, activeEl)).toBeNull();
    expect(measureIndicatorGeometry(listEl, undefined)).toBeNull();

    Object.defineProperty(activeEl, 'offsetWidth', { configurable: true, value: 0 });
    expect(measureIndicatorGeometry(listEl, activeEl)).toBeNull();

    Object.defineProperty(activeEl, 'offsetLeft', { configurable: true, value: 48 });
    Object.defineProperty(activeEl, 'offsetWidth', { configurable: true, value: 92 });
    expect(measureIndicatorGeometry(listEl, activeEl)).toEqual({
      left: 48,
      width: 92,
      ready: true,
    });
  });

  it('computes horizontal scroll targets for overflowing tab lists', () => {
    expect(computeHorizontalScrollTarget(0, 200, 200, 10, 50)).toBeNull();
    expect(computeHorizontalScrollTarget(20, 200, 500, 40, 80)).toBeNull();
    expect(computeHorizontalScrollTarget(100, 200, 500, 40, 80)).toBe(40);
    expect(computeHorizontalScrollTarget(20, 200, 500, 180, 80)).toBe(60);
  });
});
