import { describe, expect, it } from 'vitest';
import {
  DEFAULT_SAMPLE_PATH,
  MATCHED_BY_LABEL,
  SAMPLE_KIND_OPTIONS,
  parseTimeoutDraft,
  resolveTimeoutOnBlur,
} from './moviePilotHelpers';

describe('moviePilotHelpers', () => {
  it('parses valid integer timeout drafts within 1..15 and rejects invalid values', () => {
    expect(parseTimeoutDraft('1')).toBe(1);
    expect(parseTimeoutDraft(' 5 ')).toBe(5);
    expect(parseTimeoutDraft('15')).toBe(15);

    expect(parseTimeoutDraft('')).toBeNull();
    expect(parseTimeoutDraft('   ')).toBeNull();
    expect(parseTimeoutDraft('0')).toBeNull();
    expect(parseTimeoutDraft('16')).toBeNull();
    expect(parseTimeoutDraft('-3')).toBeNull();
    expect(parseTimeoutDraft('3.5')).toBeNull();
    expect(parseTimeoutDraft('abc')).toBeNull();
  });

  it('resolves timeout on blur with clamping, fallback, and overflow guard', () => {
    expect(resolveTimeoutOnBlur('4', 3)).toBe(4);
    expect(resolveTimeoutOnBlur('0', 3)).toBe(1);
    expect(resolveTimeoutOnBlur('99', 3)).toBe(15);
    expect(resolveTimeoutOnBlur('', 7)).toBe(7);
    expect(resolveTimeoutOnBlur('  ', 7)).toBe(7);
    expect(resolveTimeoutOnBlur('abc', 6)).toBe(6);
    expect(resolveTimeoutOnBlur('9'.repeat(400), 6)).toBe(3);
  });

  it('exports default sample metadata and label mappings', () => {
    expect(DEFAULT_SAMPLE_PATH).toContain('.strm');
    expect(MATCHED_BY_LABEL.movie_template).toBe('电影模板反解');
    expect(MATCHED_BY_LABEL.tv_template).toBe('剧集模板反解');
    expect(MATCHED_BY_LABEL.regex_fallback).toBe('通用正则兜底');
    expect(SAMPLE_KIND_OPTIONS.map((o) => o.value)).toEqual(['episode', 'movie']);
  });
});
