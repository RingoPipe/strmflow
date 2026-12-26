import { describe, expect, it } from 'vitest';
import {
  formatMetaSize,
  getSampleActionClassName,
  groupDuplicateConflicts,
} from './taskReportHelpers';

describe('taskReportHelpers', () => {
  it('formats metadata sizes in MB and GB and clamps negative values', () => {
    expect(formatMetaSize(-100)).toBe('0.0 MB');
    expect(formatMetaSize(150 * 1024 * 1024)).toBe('150.0 MB');
    expect(formatMetaSize(1536 * 1024 * 1024)).toBe('1.50 GB');
  });

  it('groups duplicate conflicts by kind, target, and duplicate_count', () => {
    const groups = groupDuplicateConflicts([
      {
        rel_path: 'Show/S01E01.strm',
        conflict_kind: 'duplicate_dir',
        conflict_target: '/Movies/Show',
        duplicate_count: 2,
        skipped: true,
      },
      {
        rel_path: 'Show/S01E02.strm',
        conflict_kind: 'duplicate_dir',
        conflict_target: '/Movies/Show',
        duplicate_count: 2,
        skipped: true,
      },
      {
        rel_path: 'Single.strm',
        conflict_kind: 'duplicate_file',
        conflict_target: '/Movies/Single.mkv',
        duplicate_count: 2,
        skipped: false,
      },
    ]);

    expect(groups).toHaveLength(2);
    expect(groups[0].items).toHaveLength(2);
    expect(groups[1].items).toHaveLength(1);
  });

  it('maps sample action prefixes to semantic text classes', () => {
    expect(getSampleActionClassName('[+STRM] Movie/A.strm')).toBe(
      'text-emerald-700 dark:text-emerald-400'
    );
    expect(getSampleActionClassName('[-STRM] Movie/Old.strm')).toBe(
      'text-rose-700 dark:text-rose-400'
    );
    expect(getSampleActionClassName('[跳过超大元数据] ep1.mka')).toBe(
      'text-amber-700 dark:text-amber-300'
    );
    expect(getSampleActionClassName('[同名保护] dup.strm')).toBe(
      'text-amber-700 dark:text-amber-300'
    );
    expect(getSampleActionClassName('[META] A.nfo')).toBeUndefined();
  });

  it('guards formatMetaSize, groupDuplicateConflicts, and getSampleActionClassName against malformed inputs', () => {
    expect(formatMetaSize(Number.NaN)).toBe('0.0 MB');
    expect(formatMetaSize(Number.POSITIVE_INFINITY)).toBe('0.0 MB');
    expect(groupDuplicateConflicts(null as unknown as [])).toEqual([]);
    expect(
      groupDuplicateConflicts([
        null as unknown as Parameters<typeof groupDuplicateConflicts>[0][number],
      ])
    ).toEqual([]);
    expect(getSampleActionClassName(undefined as unknown as string)).toBeUndefined();
  });
});
