import { describe, expect, it } from 'vitest';
import {
  FRIEREN_BACKDROP_DATA_URI,
  FRIEREN_POSTER_DATA_URI,
  SUZUME_BACKDROP_DATA_URI,
  SUZUME_POSTER_DATA_URI,
} from '../telegramPreviewPlaceholders';
import {
  getKeyboardButtonClass,
  parseTelegramPreviewNodes,
  resolveEffectiveButtonRows,
  resolvePreviewPosterUrl,
} from './telegramPreviewHelpers';

describe('telegramPreviewHelpers', () => {
  it('resolves poster URLs for movie and non-movie Emby scenarios and handles failed URLs', () => {
    expect(resolvePreviewPosterUrl(false, true, 'movie', null)).toBeNull();
    expect(resolvePreviewPosterUrl(true, true, 'movie', null)).toBe(SUZUME_BACKDROP_DATA_URI);
    expect(resolvePreviewPosterUrl(true, false, 'movie', null)).toBe(SUZUME_POSTER_DATA_URI);
    expect(resolvePreviewPosterUrl(true, true, 'episode', null)).toBe(FRIEREN_BACKDROP_DATA_URI);
    expect(resolvePreviewPosterUrl(true, false, undefined, null)).toBe(FRIEREN_POSTER_DATA_URI);
    expect(resolvePreviewPosterUrl(true, true, 'movie', SUZUME_BACKDROP_DATA_URI)).toBeNull();
  });

  it('resolves effective inline button rows based on flags and overrides', () => {
    expect(resolveEffectiveButtonRows(false, undefined, true)).toEqual([]);
    const custom = [[{ text: 'Open', url: 'https://example.com', style: 'primary' }]];
    expect(resolveEffectiveButtonRows(true, custom, false)).toBe(custom);
    expect(resolveEffectiveButtonRows(true, undefined, false)).toEqual([]);
    const defaults = resolveEffectiveButtonRows(true, undefined, true);
    expect(defaults).toHaveLength(2);
    expect(defaults[0][0].text).toContain('Emby');
  });

  it('parses preview nodes for empty, standard, and rich HTML inputs', () => {
    const ctx = { isDark: false, posterUrl: null, renderedTopPoster: false };
    expect(parseTelegramPreviewNodes('   ', 'rich', ctx)).toEqual([]);
    expect(parseTelegramPreviewNodes('<b>Hello</b>\n\nWorld', 'standard', ctx).length).toBe(3);
    expect(parseTelegramPreviewNodes('<p>Rich</p>', 'rich', ctx).length).toBe(1);
  });

  it('computes keyboard button classes for all style variants in light and dark themes', () => {
    expect(getKeyboardButtonClass('primary', true)).toContain('bg-[#1b3a2e]/90');
    expect(getKeyboardButtonClass('PRIMARY', false)).toContain('bg-surface-success-solid');
    expect(getKeyboardButtonClass('success', true)).toContain('bg-emerald-700/85');
    expect(getKeyboardButtonClass('success', false)).toContain('bg-surface-success-solid');
    expect(getKeyboardButtonClass('danger', true)).toContain('bg-rose-700/85');
    expect(getKeyboardButtonClass('danger', false)).toContain('bg-surface-danger-solid');
    expect(getKeyboardButtonClass(undefined, true)).toContain('bg-[#1d2c3d]/90');
    expect(getKeyboardButtonClass('', false)).toContain('bg-white/85');
  });
});
