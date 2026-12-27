import { describe, expect, it } from 'vitest';
import {
  computeJobElapsedSec,
  formatBytes,
  formatCompactTime,
  formatDuration,
  formatElapsed,
  formatEpoch,
  formatNodeScale,
  formatShortTime,
  formatUnixTime,
} from './format';

describe('formatBytes', () => {
  it('handles zero, negative, and non-finite inputs with default or custom emptyLabel', () => {
    expect(formatBytes(0)).toBe('0 B');
    expect(formatBytes(-10)).toBe('0 B');
    expect(formatBytes(Number.NaN)).toBe('0 B');
    expect(formatBytes(Number.POSITIVE_INFINITY)).toBe('0 B');
    expect(formatBytes(0, { emptyLabel: '' })).toBe('');
  });

  it('formats compact (default), fixed2, and dashboard styles accurately', () => {
    expect(formatBytes(512)).toBe('512 B');
    expect(formatBytes(1536)).toBe('1.5 KB');
    expect(formatBytes(150 * 1024)).toBe('150 KB');
    expect(formatBytes(2.5 * 1024 * 1024)).toBe('2.5 MB');
    expect(formatBytes(3.25 * 1024 * 1024 * 1024)).toBe('3.3 GB');
    expect(formatBytes(2 * 1024 ** 4)).toBe('2.0 TB');

    expect(formatBytes(512, { style: 'fixed2' })).toBe('512 B');
    expect(formatBytes(1536, { style: 'fixed2' })).toBe('2 KB');
    expect(formatBytes(2.5 * 1024 * 1024, { style: 'fixed2' })).toBe('2.50 MB');
    expect(formatBytes(50, { style: 'dashboard' })).toBe('50.0 B');
    expect(formatBytes(250, { style: 'dashboard' })).toBe('250 B');
  });
});

describe('formatNodeScale', () => {
  it('formats large node counts in 万 and small counts with locale separators', () => {
    expect(formatNodeScale(12500)).toBe('1.3 万');
    expect(formatNodeScale(999)).toBe('999');
  });

  it('clamps non-finite and non-positive node counts to 0', () => {
    expect(formatNodeScale(0)).toBe('0');
    expect(formatNodeScale(-42)).toBe('0');
    expect(formatNodeScale(Number.NaN)).toBe('0');
    expect(formatNodeScale(Number.POSITIVE_INFINITY)).toBe('0');
  });
});

describe('time and duration formatters', () => {
  it('formats epoch seconds to YYYY-MM-DD and handles invalid values', () => {
    expect(formatEpoch(0)).toBe('-');
    expect(formatEpoch(-1)).toBe('-');
    expect(formatEpoch(1e20)).toBe('-');
    expect(formatEpoch(1704067200)).toBe('2024-01-01');
  });

  it('formats unix timestamps to YYYY-MM-DD HH:mm and handles invalid values', () => {
    expect(formatUnixTime(0)).toBe('-');
    expect(formatUnixTime(-5)).toBe('-');
    expect(formatUnixTime(1e20)).toBe('-');
    expect(formatUnixTime(1704067200)).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}$/);
  });

  it('formats relative short time and falls back on invalid dates', () => {
    const now = Date.UTC(2026, 5, 15, 12, 0, 0);
    expect(formatShortTime(new Date(now - 30_000).toISOString(), now)).toBe('刚刚');
    expect(formatShortTime(new Date(now - 5 * 60_000).toISOString(), now)).toBe('5 分钟前');
    expect(formatShortTime(new Date(now - 3 * 3600_000).toISOString(), now)).toBe('3 小时前');
    expect(formatShortTime(new Date(now - 2 * 86400_000).toISOString(), now)).toMatch(
      /^\d{2}-\d{2} \d{2}:\d{2}$/
    );
    expect(formatShortTime('not-a-date', now)).toBe('not-a-date');
  });

  it('formats compact time with main clock and relative suffix', () => {
    const now = Date.UTC(2026, 5, 15, 12, 0, 0);
    expect(formatCompactTime(new Date(now - 20_000).toISOString(), now).rel).toBe('刚刚');
    expect(formatCompactTime(new Date(now + 60_000).toISOString(), now).rel).toBe('刚刚');
    expect(formatCompactTime(new Date(now - 10 * 60_000).toISOString(), now).rel).toBe('10 分钟前');
    expect(formatCompactTime(new Date(now - 4 * 3600_000).toISOString(), now).rel).toBe('4 小时前');
    const res = formatCompactTime(new Date(now - 2 * 86400_000).toISOString(), now);
    expect(res.main).toMatch(/^\d{2}-\d{2} \d{2}:\d{2}:\d{2}$/);
    expect(res.rel).toBe('2 天前');
    expect(formatCompactTime('bad-ts', now)).toEqual({ main: 'bad-ts', rel: '' });
  });

  it('formats millisecond durations and MM:SS elapsed seconds', () => {
    expect(formatDuration(450)).toBe('450 ms');
    expect(formatDuration(1525)).toBe('1.52 s');
    expect(formatElapsed(0)).toBe('00:00');
    expect(formatElapsed(-5)).toBe('00:00');
    expect(formatElapsed(125)).toBe('02:05');
  });

  it('computes job elapsed seconds with server offset, pause freeze, and started_at fallback', () => {
    const fetchedAt = 10_000;
    const now = 15_400;
    expect(
      computeJobElapsedSec(
        { state: 'running', elapsed_seconds: 20, started_at: '2026-01-01T00:00:00Z' },
        now,
        fetchedAt
      )
    ).toBe(25);
    expect(
      computeJobElapsedSec(
        { state: 'paused', elapsed_seconds: 20, started_at: '2026-01-01T00:00:00Z' },
        now,
        fetchedAt
      )
    ).toBe(20);
    expect(
      computeJobElapsedSec(
        { state: 'running', started_at: new Date(now - 12_000).toISOString() },
        now,
        fetchedAt
      )
    ).toBe(12);
  });

  it('guards non-finite and invalid values across time, duration, and job elapsed formatters', () => {
    expect(formatEpoch(Number.NaN)).toBe('-');
    expect(formatEpoch(Number.POSITIVE_INFINITY)).toBe('-');
    expect(formatUnixTime(Number.NaN)).toBe('-');
    expect(formatUnixTime(Number.POSITIVE_INFINITY)).toBe('-');

    expect(formatDuration(-50)).toBe('0 ms');
    expect(formatDuration(Number.NaN)).toBe('0 ms');
    expect(formatDuration(Number.POSITIVE_INFINITY)).toBe('0 ms');

    expect(formatElapsed(Number.NaN)).toBe('00:00');
    expect(formatElapsed(Number.POSITIVE_INFINITY)).toBe('00:00');

    const recentIso = new Date(Date.now() - 10_000).toISOString();
    expect(formatShortTime(recentIso, Number.NaN)).toBe('刚刚');
    expect(formatCompactTime(recentIso, Number.NaN).rel).toBe('刚刚');

    expect(
      computeJobElapsedSec(
        { state: 'running', elapsed_seconds: Number.NaN, started_at: 'invalid-date' },
        15_000,
        10_000
      )
    ).toBe(0);
    expect(
      computeJobElapsedSec(
        { state: 'running', elapsed_seconds: -5, started_at: '2026-01-01T00:00:00Z' },
        Number.NaN,
        10_000
      )
    ).toBe(0);
    expect(
      computeJobElapsedSec(
        { state: 'running', elapsed_seconds: 12, started_at: '2026-01-01T00:00:00Z' },
        15_000,
        Number.NaN
      )
    ).toBe(12);

    expect(formatShortTime('')).toBe('');
    expect(formatShortTime('   ')).toBe('');
    expect(formatShortTime(null as unknown as string)).toBe('');
    expect(formatCompactTime('')).toEqual({ main: '', rel: '' });
    expect(formatCompactTime('   ')).toEqual({ main: '', rel: '' });
    expect(formatCompactTime(null as unknown as string)).toEqual({ main: '', rel: '' });
    expect(
      computeJobElapsedSec(
        { state: 'running', started_at: null as unknown as string },
        15_000,
        10_000
      )
    ).toBe(0);
    expect(computeJobElapsedSec({ state: 'running', started_at: '   ' }, 15_000, 10_000)).toBe(0);
  });
});
