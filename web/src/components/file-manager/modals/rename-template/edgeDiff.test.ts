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
  });

  describe('computeEdgeDiff', () => {
    it('does not treat mismatched extensions as shared suffix', () => {
      expect(computeEdgeDiff('Movie.mkv', 'Movie.mp4')).toEqual({
        prefix: 'Movie.m',
        oldMid: 'kv',
        newMid: 'p4',
        suffix: '',
      });
    });
  });
});
