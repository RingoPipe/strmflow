import { describe, expect, it } from 'vitest';
import {
  DEFAULT_TEMPLATE_TOKENS,
  RENAME_TEMPLATE_FIELDS,
  RENAME_TEMPLATE_PRESETS,
  computeEdgeDiff,
} from './renameTemplateHelpers';

describe('renameTemplateHelpers', () => {
  describe('computeEdgeDiff', () => {
    it('returns empty middle segments for identical strings', () => {
      expect(computeEdgeDiff('Show S01E01.mkv', 'Show S01E01.mkv')).toEqual({
        prefix: 'Show S01E01.mkv',
        oldMid: '',
        newMid: '',
        suffix: '',
      });
    });

    it('extracts common prefix and suffix around changed middle text', () => {
      expect(computeEdgeDiff('Show S01E01.mkv', 'Show S02E01.mkv')).toEqual({
        prefix: 'Show S0',
        oldMid: '1',
        newMid: '2',
        suffix: 'E01.mkv',
      });
    });

    it('handles pure insertions and deletions without overlapping prefix and suffix', () => {
      expect(computeEdgeDiff('Movie.mkv', 'Movie (2024).mkv')).toEqual({
        prefix: 'Movie',
        oldMid: '',
        newMid: ' (2024)',
        suffix: '.mkv',
      });
      expect(computeEdgeDiff('Movie (2024).mkv', 'Movie.mkv')).toEqual({
        prefix: 'Movie',
        oldMid: ' (2024)',
        newMid: '',
        suffix: '.mkv',
      });
    });

    it('preserves multi-byte CJK and emoji surrogate pairs cleanly', () => {
      expect(computeEdgeDiff('🎬 葬送的芙莉莲 01.mkv', '🎬 葬送的芙莉莲 S01E01.mkv')).toEqual({
        prefix: '🎬 葬送的芙莉莲 ',
        oldMid: '',
        newMid: 'S01E',
        suffix: '01.mkv',
      });
    });

    it('handles completely disjoint strings', () => {
      expect(computeEdgeDiff('abc', 'xyz')).toEqual({
        prefix: '',
        oldMid: 'abc',
        newMid: 'xyz',
        suffix: '',
      });
    });

    it('keeps NFD combining marks and Emoji ZWJ sequences intact across diff boundaries', () => {
      expect(computeEdgeDiff('カ\u3099フェ.mkv', 'カフェ.mkv')).toEqual({
        prefix: '',
        oldMid: 'カ\u3099',
        newMid: 'カ',
        suffix: 'フェ.mkv',
      });
      expect(computeEdgeDiff('👨‍👩‍👧.mkv', '👨‍👩‍👦.mkv')).toEqual({
        prefix: '',
        oldMid: '👨‍👩‍👧',
        newMid: '👨‍👩‍👦',
        suffix: '.mkv',
      });
    });

    it('aligns insertions and deletions cleanly on CJK brackets and fullwidth spaces', () => {
      expect(computeEdgeDiff('番剧「1080p」.mkv', '番剧「x265」「1080p」.mkv')).toEqual({
        prefix: '番剧',
        oldMid: '',
        newMid: '「x265」',
        suffix: '「1080p」.mkv',
      });
      expect(computeEdgeDiff('番剧『x265』『1080p』.mkv', '番剧『1080p』.mkv')).toEqual({
        prefix: '番剧',
        oldMid: '『x265』',
        newMid: '',
        suffix: '『1080p』.mkv',
      });
      expect(computeEdgeDiff('番剧\u300001.mkv', '番剧\u3000S01\u300001.mkv')).toEqual({
        prefix: '番剧',
        oldMid: '',
        newMid: '\u3000S01',
        suffix: '\u300001.mkv',
      });
    });

    it('falls back to Array.from when Intl.Segmenter is unavailable', () => {
      const intlObj = Intl as typeof Intl & { Segmenter?: unknown };
      const originalDescriptor = Object.getOwnPropertyDescriptor(intlObj, 'Segmenter');
      Object.defineProperty(intlObj, 'Segmenter', {
        configurable: true,
        writable: true,
        value: undefined,
      });
      try {
        expect(computeEdgeDiff('番剧「1080p」.mkv', '番剧「x265」「1080p」.mkv')).toEqual({
          prefix: '番剧',
          oldMid: '',
          newMid: '「x265」',
          suffix: '「1080p」.mkv',
        });
      } finally {
        if (originalDescriptor) {
          Object.defineProperty(intlObj, 'Segmenter', originalDescriptor);
        } else {
          Reflect.deleteProperty(intlObj, 'Segmenter');
        }
      }
    });
  });

  describe('presets and field definitions', () => {
    it('defines movie-standard preset with optional year and resolution tokens and no hardcoded parens', () => {
      const moviePreset = RENAME_TEMPLATE_PRESETS.find((p) => p.id === 'movie-standard');
      expect(moviePreset).toBeDefined();

      const textTokens = moviePreset?.tokens.filter((t) => t.kind === 'text') ?? [];
      expect(textTokens).toEqual([]);

      const yearToken = moviePreset?.tokens.find((t) => t.kind === 'field' && t.value === 'year');
      expect(yearToken).toEqual({
        kind: 'field',
        value: 'year',
        prefix: ' (',
        suffix: ')',
        optional: true,
      });

      const resToken = moviePreset?.tokens.find(
        (t) => t.kind === 'field' && t.value === 'resolution'
      );
      expect(resToken).toEqual({
        kind: 'field',
        value: 'resolution',
        prefix: ' - ',
        suffix: '',
        optional: true,
      });
    });

    it('exposes valid field keys across all presets and default tokens', () => {
      const validKeys = new Set(RENAME_TEMPLATE_FIELDS.map((f) => f.key));
      for (const tok of DEFAULT_TEMPLATE_TOKENS) {
        if (tok.kind === 'field') {
          expect(validKeys.has(tok.value)).toBe(true);
        }
      }
      for (const preset of RENAME_TEMPLATE_PRESETS) {
        expect(preset.tokens.length).toBeGreaterThan(0);
        for (const tok of preset.tokens) {
          if (tok.kind === 'field') {
            expect(validKeys.has(tok.value)).toBe(true);
          }
        }
      }
    });
  });
});
