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
