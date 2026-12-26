import { describe, expect, it } from 'vitest';
import {
  charVisualWidth,
  measureVisualWidth,
  splitMiddlePath,
  truncatePathMiddle,
} from './pathTruncate';

describe('pathTruncate', () => {
  it('measures ASCII and CJK visual widths accurately', () => {
    expect(charVisualWidth('A')).toBe(1);
    expect(charVisualWidth('葬')).toBe(2);
    expect(charVisualWidth('！')).toBe(2);
    expect(measureVisualWidth('')).toBe(0);
    expect(measureVisualWidth('S01E27.strm')).toBe(11);
    expect(measureVisualWidth('葬送的芙莉莲')).toBe(12);
    expect(measureVisualWidth('[Sakurato] 葬送的芙莉莲')).toBe(23);
  });

  it('does not split empty or short strings', () => {
    expect(splitMiddlePath('')).toEqual({ head: '', tail: '' });
    expect(splitMiddlePath('Inception.strm')).toEqual({ head: 'Inception.strm', tail: '' });
    expect(splitMiddlePath('短文件名.mkv')).toEqual({ head: '短文件名.mkv', tail: '' });
  });

  it('splits 80-character CJK filenames while preserving episode tokens and extensions', () => {
    const longCjk =
      '/番剧/2025春季新番/[Sakurato] 葬送的芙莉莲 Sousou no Frieren [BDrip 1080p HEVC-10bit]/[Sakurato] 葬送的芙莉莲 - S01E27 [CHS_JPN].strm';
    const { head, tail } = splitMiddlePath(longCjk);

    expect(head + tail).toBe(longCjk);
    expect(head.startsWith('/番剧/2025春季新番/')).toBe(true);
    expect(tail).toContain('S01E27');
    expect(tail.endsWith('.strm')).toBe(true);
  });

  it('preserves multi-dot subtitle and archive extensions', () => {
    const subPath =
      '/Media/Anime/Sousou no Frieren/Season 01/Frieren.Beyond.Journeys.End.S01E27.zh-Hans.ass';
    const subSplit = splitMiddlePath(subPath);
    expect(subSplit.head + subSplit.tail).toBe(subPath);
    expect(subSplit.tail).toContain('S01E27');
    expect(subSplit.tail.endsWith('.zh-Hans.ass')).toBe(true);

    const archivePath = '/backups/library/metadata/strmflow-export-2026-12-16-full-snapshot.tar.gz';
    const archiveSplit = splitMiddlePath(archivePath);
    expect(archiveSplit.head + archiveSplit.tail).toBe(archivePath);
    expect(archiveSplit.tail.endsWith('.tar.gz')).toBe(true);
  });

  it('handles Chinese episode labels, trailing slashes, and extensionless long names', () => {
    const cnEpisode =
      '/国产动画/凡人修仙传_年番_高码率重制收藏版/凡人修仙传_星海飞驰篇_第124集.mkv';
    const cnSplit = splitMiddlePath(cnEpisode);
    expect(cnSplit.head + cnSplit.tail).toBe(cnEpisode);
    expect(cnSplit.tail).toContain('第124集.mkv');

    const trailingSlash = '/Media/Anime/VeryLongDirectoryNameForSeasonOneCollection/';
    const slashSplit = splitMiddlePath(trailingSlash);
    expect(slashSplit.head + slashSplit.tail).toBe(trailingSlash);
    expect(slashSplit.tail.endsWith('/')).toBe(true);

    const noExt = 'VeryLongDirectoryNameWithoutAnyFileExtensionAtAllInTheCloudDriveRoot';
    const noExtSplit = splitMiddlePath(noExt);
    expect(noExtSplit.head + noExtSplit.tail).toBe(noExt);
    expect(noExtSplit.tail.length).toBeGreaterThan(0);

    const shortHeadLeaf = 'a/VeryLongLeafNameWithoutSplitBudget';
    const shortHeadSplit = splitMiddlePath(shortHeadLeaf);
    expect(shortHeadSplit.head + shortHeadSplit.tail).toBe(shortHeadLeaf);
    expect(shortHeadSplit.tail.length).toBeGreaterThan(0);

    const tinyHead = 'ab/ShortLeaf1234567890.mkv';
    const tinyHeadSplit = splitMiddlePath(tinyHead);
    expect(tinyHeadSplit.head + tinyHeadSplit.tail).toBe(tinyHead);
  });

  it('truncates long paths in the middle and returns short paths unchanged without ellipsis', () => {
    expect(truncatePathMiddle('', 20)).toBe('');
    expect(truncatePathMiddle('short.mkv', 0)).toBe('short.mkv');
    expect(truncatePathMiddle('short.mkv', 20)).toBe('short.mkv');
    expect(truncatePathMiddle('very-long-filename.mkv', 3)).toBe('…');

    const longCjk =
      '/番剧/2025春季新番/[Sakurato] 葬送的芙莉莲 Sousou no Frieren [BDrip 1080p]/[Sakurato] 葬送的芙莉莲 - S01E28 [CHS_JPN].strm';
    const truncated = truncatePathMiddle(longCjk, 44);
    expect(truncated).toContain('…');
    expect(truncated.startsWith('/番剧/')).toBe(true);
    expect(truncated).toContain('S01E28');
    expect(truncated.endsWith('.strm')).toBe(true);

    const multiDot = '/Shows/LongSeriesTitle/Season01/LongSeriesTitle.2025.2160p.HDR10.chs.srt';
    const truncatedSub = truncatePathMiddle(multiDot, 36);
    expect(truncatedSub).toContain('…');
    expect(truncatedSub.startsWith('/Shows/')).toBe(true);
    expect(truncatedSub.endsWith('.chs.srt')).toBe(true);

    const tightMultiDot = '/Media/Anime/VeryLongSubtitleName.zh-Hans.ass';
    const tightTruncated = truncatePathMiddle(tightMultiDot, 14);
    expect(measureVisualWidth(tightTruncated)).toBeLessThanOrEqual(14);
  });

  it('supports Windows backslash separators and avoids mid-word episode regex false positives', () => {
    const winPath =
      'D:\\Media\\Anime\\2025_Spring\\[Sakurato] 葬送的芙莉莲 - S01E27 [CHS_JPN].strm';
    const winSplit = splitMiddlePath(winPath);
    expect(winSplit.head + winSplit.tail).toBe(winPath);
    expect(winSplit.tail).toContain('S01E27');
    expect(winSplit.tail.endsWith('.strm')).toBe(true);

    const winTrailing = 'D:\\Media\\Anime\\VeryLongDirectoryNameForSeasonOne\\';
    const winTrailingSplit = splitMiddlePath(winTrailing);
    expect(winTrailingSplit.head + winTrailingSplit.tail).toBe(winTrailing);
    expect(winTrailingSplit.tail.endsWith('\\')).toBe(true);

    const moviePath = '/Media/Movies/2025/Collection/Movie2025.mkv';
    const movieSplit = splitMiddlePath(moviePath);
    expect(movieSplit.head + movieSplit.tail).toBe(moviePath);
    expect(movieSplit.tail).toBe('Movie2025.mkv');

    const downloadPath = '/Media/Downloads/2025/Download_Archive_Final.mkv';
    const downloadSplit = splitMiddlePath(downloadPath);
    expect(downloadSplit.head + downloadSplit.tail).toBe(downloadPath);
    expect(downloadSplit.tail.startsWith('oad')).toBe(false);

    const supernovaPath = '/Media/SciFi/2025/Supernova_Directors_Cut.mkv';
    const supernovaSplit = splitMiddlePath(supernovaPath);
    expect(supernovaSplit.head + supernovaSplit.tail).toBe(supernovaPath);
    expect(supernovaSplit.tail.startsWith('ova')).toBe(false);

    const ovalPath = '/Media/Docs/2025/Oval_Office_Documentary_2025.mkv';
    const ovalSplit = splitMiddlePath(ovalPath);
    expect(ovalSplit.head + ovalSplit.tail).toBe(ovalPath);
    expect(ovalSplit.tail.startsWith('Oval')).toBe(false);

    const validOvaPath = '/Media/Anime/Frieren/Season 01/Frieren - OVA01 [1080p].mkv';
    const validOvaSplit = splitMiddlePath(validOvaPath);
    expect(validOvaSplit.head + validOvaSplit.tail).toBe(validOvaPath);
    expect(validOvaSplit.tail).toContain('OVA01');

    // Leading separator trimmed when full episode match exceeds maxTailUnits (28)
    const trimmedEpPath = '/Media/Shows/LongPrefix --- S01E01_12345678901234567.mkv';
    const trimmedEpSplit = splitMiddlePath(trimmedEpPath);
    expect(trimmedEpSplit.head + trimmedEpSplit.tail).toBe(trimmedEpPath);
    expect(trimmedEpSplit.tail).toBe('S01E01_12345678901234567.mkv');

    // Tight maxUnits boundary with wide CJK characters
    const tightCjk = truncatePathMiddle('葬送的芙莉莲第一季全集高清收藏版.mkv', 4);
    expect(tightCjk).toContain('…');
    expect(measureVisualWidth(tightCjk)).toBeLessThanOrEqual(4);
  });

  it('handles empty char width, fullwidth/supplementary CJK ranges, narrow heads, and zero stem budget', () => {
    expect(charVisualWidth('')).toBe(1);
    expect(charVisualWidth('￥')).toBe(2);
    expect(charVisualWidth('𠀀')).toBe(2);

    // Splits while preserving at least MIN_HEAD_VISUAL_UNITS (6) in head
    const shortPrefixLongLeaf = 'ab/VeryLongFileName1234.mkv';
    const splitRes = splitMiddlePath(shortPrefixLongLeaf);
    expect(splitRes.head + splitRes.tail).toBe(shortPrefixLongLeaf);
    expect(measureVisualWidth(splitRes.head)).toBeGreaterThanOrEqual(6);

    // Multi-dot extension consumes the entire tail budget (stemBudget === 0)
    const exactExtBudget = truncatePathMiddle('/dir/VeryLongSubtitleFileName.zh-Hans.ass', 23);
    expect(exactExtBudget).toContain('…');
    expect(exactExtBudget.endsWith('.zh-Hans.ass')).toBe(true);
    expect(measureVisualWidth(exactExtBudget)).toBeLessThanOrEqual(23);

    // Wide CJK leaf preserves single-character head and tail within tight maxUnits
    const cjkTight = truncatePathMiddle('葬送的芙莉莲第一季全集高清收藏版', 5);
    expect(cjkTight).toBe('葬…版');
    expect(measureVisualWidth(cjkTight)).toBeLessThanOrEqual(5);

    // Non-finite maxUnits and nullish inputs never crash or produce lone ellipsis
    expect(truncatePathMiddle('/Media/LongPath/Movie.mkv', Number.NaN)).toBe(
      '/Media/LongPath/Movie.mkv'
    );
    expect(truncatePathMiddle('/Media/LongPath/Movie.mkv', Number.POSITIVE_INFINITY)).toBe(
      '/Media/LongPath/Movie.mkv'
    );
    expect(truncatePathMiddle('/Media/LongPath/Movie.mkv', Number.NEGATIVE_INFINITY)).toBe(
      '/Media/LongPath/Movie.mkv'
    );
    expect(measureVisualWidth(undefined as unknown as string)).toBe(0);
  });
});
