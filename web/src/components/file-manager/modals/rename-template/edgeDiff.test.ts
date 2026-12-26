import { describe, expect, it } from 'vitest';
import { computeEdgeDiff, segmentGraphemes, splitSharedExtension } from './edgeDiff';

describe('edgeDiff helpers', () => {
  describe('splitSharedExtension', () => {
    it('splits matching file extensions for plain names and POSIX/Windows paths', () => {
      expect(splitSharedExtension('Show 01.mkv', 'Show S01E01.mkv')).toEqual({
        oldStem: 'Show 01',
        newStem: 'Show S01E01',
        sharedExt: '.mkv',
      });
      expect(splitSharedExtension('/media/a/ep1.mp4', '/media/a/S01E01.mp4')).toEqual({
        oldStem: '/media/a/ep1',
        newStem: '/media/a/S01E01',
        sharedExt: '.mp4',
      });
      expect(splitSharedExtension('C:\\media\\ep1.mkv', 'C:\\media\\S01E01.mkv')).toEqual({
        oldStem: 'C:\\media\\ep1',
        newStem: 'C:\\media\\S01E01',
        sharedExt: '.mkv',
      });
    });

    it('keeps full text when extensions differ, are hidden dotfiles, or contain whitespace', () => {
      expect(splitSharedExtension('movie.mkv', 'movie.mp4')).toEqual({
        oldStem: 'movie.mkv',
        newStem: 'movie.mp4',
        sharedExt: '',
      });
      expect(splitSharedExtension('.env', '.env.local')).toEqual({
        oldStem: '.env',
        newStem: '.env.local',
        sharedExt: '',
      });
      expect(splitSharedExtension('/dir/.gitignore', '/dir/.gitignore')).toEqual({
        oldStem: '/dir/.gitignore',
        newStem: '/dir/.gitignore',
        sharedExt: '',
      });
      expect(splitSharedExtension('file.v1 copy', 'other.v1 copy')).toEqual({
        oldStem: 'file.v1 copy',
        newStem: 'other.v1 copy',
        sharedExt: '',
      });
      expect(splitSharedExtension('trailing.', 'other.')).toEqual({
        oldStem: 'trailing.',
        newStem: 'other.',
        sharedExt: '',
      });
    });
  });

  describe('segmentGraphemes', () => {
    it('segments ASCII, CJK, combining marks, and ZWJ emoji clusters', () => {
      expect(segmentGraphemes('ab')).toEqual(['a', 'b']);
      expect(segmentGraphemes('カ\u3099フェ')).toEqual(['カ\u3099', 'フ', 'ェ']);
      expect(segmentGraphemes('👨‍👩‍👧!')).toEqual(['👨‍👩‍👧', '!']);
    });

    it('falls back to Array.from when Intl.Segmenter is unavailable', () => {
      const intlObj = Intl as unknown as { Segmenter?: unknown };
      const originalDescriptor = Object.getOwnPropertyDescriptor(intlObj, 'Segmenter');
      Object.defineProperty(intlObj, 'Segmenter', {
        configurable: true,
        writable: true,
        value: undefined,
      });

      try {
        expect(segmentGraphemes('🎬剧集')).toEqual(['🎬', '剧', '集']);
      } finally {
        if (originalDescriptor) {
          Object.defineProperty(intlObj, 'Segmenter', originalDescriptor);
        }
      }
    });
  });

  describe('computeEdgeDiff', () => {
    it('returns unchanged prefix when old and new names are identical', () => {
      expect(computeEdgeDiff('千与千寻 (2001).mkv', '千与千寻 (2001).mkv')).toEqual({
        prefix: '千与千寻 (2001).mkv',
        oldMid: '',
        newMid: '',
        suffix: '',
      });
    });

    it('does not treat mismatched extensions as shared suffix', () => {
      expect(computeEdgeDiff('Movie.mkv', 'Movie.mp4')).toEqual({
        prefix: 'Movie.m',
        oldMid: 'kv',
        newMid: 'p4',
        suffix: '',
      });
    });

    it('aligns CJK full-width bracket and ideographic space delimiters on insertions and deletions', () => {
      expect(
        computeEdgeDiff('进击的巨人【1080p】.mkv', '进击的巨人【字幕组】【1080p】.mkv')
      ).toEqual({
        prefix: '进击的巨人',
        oldMid: '',
        newMid: '【字幕组】',
        suffix: '【1080p】.mkv',
      });

      expect(computeEdgeDiff('番剧\u3000第一季\u300001.mkv', '番剧\u300001.mkv')).toEqual({
        prefix: '番剧',
        oldMid: '\u3000第一季',
        newMid: '',
        suffix: '\u300001.mkv',
      });

      expect(computeEdgeDiff('🎬剧集 01.mkv', '🎬剧集 S01E01.mkv')).toEqual({
        prefix: '🎬剧集 ',
        oldMid: '',
        newMid: 'S01E',
        suffix: '01.mkv',
      });
    });
  });
});
