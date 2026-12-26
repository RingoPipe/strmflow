import { describe, expect, it } from 'vitest';
import { buildBatchRenameRulePayload } from './batchRenameRulePayload';
import { initialBatchRenameState, type BatchRenameRuleState } from './batchRenameState';

function makeRuleState(overrides: Partial<BatchRenameRuleState> = {}): BatchRenameRuleState {
  return {
    ...initialBatchRenameState.rule,
    ...overrides,
  };
}

describe('buildBatchRenameRulePayload', () => {
  it('sanitizes non-finite, negative, and fractional numeric fields with safe bounds', () => {
    const payload = buildBatchRenameRulePayload(
      makeRuleState({
        mode: 'episode',
        season: 'abc',
        trimStart: Number.NaN,
        trimEnd: -3.7,
        epOffset: Number.POSITIVE_INFINITY,
        epPad: 0,
        startNum: -5,
        step: 0.4,
      })
    );

    expect(payload.season).toBeNull();
    expect(payload.trim_start).toBe(0);
    expect(payload.trim_end).toBe(0);
    expect(payload.ep_offset).toBe(0);
    expect(payload.ep_pad).toBe(1);
    expect(payload.start_num).toBe(0);
    expect(payload.step).toBe(1);
    expect(payload.template).toBe(initialBatchRenameState.rule.episodeTpl);
    expect(payload.template_tokens).toBeUndefined();
    expect(payload.field_overrides).toBeUndefined();
  });

  it('truncates signed offsets and parses S-prefixed template season overrides', () => {
    const upperPayload = buildBatchRenameRulePayload(
      makeRuleState({
        mode: 'template',
        fieldOverrides: { season: ' S02 ', title: '进击的巨人' },
        epOffset: -2.9,
        epPad: 3.8,
        trimStart: 1.9,
        trimEnd: 2.2,
      })
    );

    expect(upperPayload.season).toBe(2);
    expect(upperPayload.ep_offset).toBe(-2);
    expect(upperPayload.ep_pad).toBe(3);
    expect(upperPayload.trim_start).toBe(1);
    expect(upperPayload.trim_end).toBe(2);
    expect(upperPayload.template_tokens).toEqual(initialBatchRenameState.rule.templateTokens);
    expect(upperPayload.field_overrides).toEqual({ season: ' S02 ', title: '进击的巨人' });

    const lowerPayload = buildBatchRenameRulePayload(
      makeRuleState({
        mode: 'template',
        fieldOverrides: { season: 's0' },
      })
    );
    expect(lowerPayload.season).toBe(0);

    const invalidTemplateSeason = buildBatchRenameRulePayload(
      makeRuleState({
        mode: 'template',
        fieldOverrides: { season: 'S-invalid' },
      })
    );
    expect(invalidTemplateSeason.season).toBeNull();
  });

  it('uses seqTpl in non-episode modes and omits template tokens outside template mode', () => {
    const payload = buildBatchRenameRulePayload(
      makeRuleState({
        mode: 'sequence',
        season: '4',
        seqTpl: '第{num}集_{orig}',
        startNum: 10,
        step: 2,
      })
    );

    expect(payload.season).toBe(4);
    expect(payload.template).toBe('第{num}集_{orig}');
    expect(payload.start_num).toBe(10);
    expect(payload.step).toBe(2);
    expect(payload.template_tokens).toBeUndefined();
    expect(payload.field_overrides).toBeUndefined();
  });
});
