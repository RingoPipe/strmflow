import { describe, expect, it } from 'vitest';
import type { SeasonCatalogDetail, VersionEpisodeCell } from '../../../types/mediaCatalog';
import { buildCellTooltip, computeMatrixLayout, formatBytesShort } from './episodeMatrixUtils';

function makeSeason(expectedEpisodes: number, versionCellCount = 0): SeasonCatalogDetail {
  const cells: VersionEpisodeCell[] = Array.from({ length: versionCellCount }, (_, idx) => ({
    episode: idx + 1,
    state: 'present',
    file_name: `E${idx + 1}.mkv`,
    file_size: 1024,
    air_date: '',
    ep_title: '',
  }));
  return {
    season_number: 1,
    season_name: 'Season 1',
    folder_id: 'sf1',
    folder_name: 'Season 1',
    expected_episodes: expectedEpisodes,
    aired_episodes: expectedEpisodes,
    season_ended: false,
    latest_air_date: '',
    versions:
      versionCellCount > 0
        ? [
            {
              version_key: 'Grp · 1080p',
              release_group: 'Grp',
              quality: '1080p',
              language: '',
              present_count: versionCellCount,
              expected_count: expectedEpisodes,
              aired_count: expectedEpisodes,
              complete: false,
              latest_modified_at: 1700000000,
              cells,
            },
          ]
        : [],
  };
}

describe('episodeMatrixUtils', () => {
  it('formats byte sizes across empty, KB, MB, and GB thresholds', () => {
    expect(formatBytesShort(0)).toBe('');
    expect(formatBytesShort(-512)).toBe('');
    expect(formatBytesShort(2048)).toBe('2 KB');
    expect(formatBytesShort(5 * 1024 * 1024)).toBe('5 MB');
    expect(formatBytesShort(2.5 * 1024 ** 3)).toBe('2.50 GB');
  });

  it('builds tooltips for present, aired_missing, and unaired cells with optional fields', () => {
    expect(
      buildCellTooltip({
        episode: 1,
        state: 'present',
        file_name: 'Ep01.mkv',
        file_size: 2 * 1024 ** 3,
        air_date: '2026-01-01',
        ep_title: '序章',
      })
    ).toBe('第 1 集\n序章\n播出: 2026-01-01\n已入库 · Ep01.mkv (2.00 GB)');

    expect(
      buildCellTooltip({
        episode: 2,
        state: 'present',
        file_name: '',
        file_size: 0,
        air_date: '',
        ep_title: '',
      })
    ).toBe('第 2 集\n已入库');

    expect(
      buildCellTooltip({
        episode: 3,
        state: 'aired_missing',
        file_name: '',
        file_size: 0,
        air_date: '2026-01-15',
        ep_title: '',
      })
    ).toBe('第 3 集\n播出: 2026-01-15\n官方已播出 · 本版本未入库');

    expect(
      buildCellTooltip({
        episode: 4,
        state: 'unaired',
        file_name: '',
        file_size: 0,
        air_date: '',
        ep_title: '',
      })
    ).toBe('第 4 集\n官方尚未播出');
  });

  it('computes matrix layout metrics across short, medium, long, and empty seasons', () => {
    const empty = computeMatrixLayout(makeSeason(0), false);
    expect(empty.epCount).toBe(0);
    expect(empty.epNumbers).toEqual([]);
    expect(empty.cellMinPx).toBe(20);
    expect(empty.denseGrid).toBe(false);
    expect(empty.stickyAction).toBe(false);
    expect(empty.rowGridCols).toBe('grid-cols-[minmax(130px,176px)_1fr_64px]');

    const medium = computeMatrixLayout(makeSeason(12, 20), true);
    expect(medium.epCount).toBe(20);
    expect(medium.epNumbers).toHaveLength(20);
    expect(medium.cellMinPx).toBe(14);
    expect(medium.denseGrid).toBe(true);
    expect(medium.stickyAction).toBe(false);
    expect(medium.rowGridCols).toBe('grid-cols-[minmax(120px,156px)_1fr_54px_88px]');

    const long = computeMatrixLayout(makeSeason(28), true);
    expect(long.epCount).toBe(28);
    expect(long.cellMinPx).toBe(12);
    expect(long.denseGrid).toBe(true);
    expect(long.stickyAction).toBe(true);

    const boundary16 = computeMatrixLayout(makeSeason(16), true);
    expect(boundary16.denseGrid).toBe(false);
    expect(boundary16.cellMinPx).toBe(20);
    expect(boundary16.stickyAction).toBe(false);

    const boundary17 = computeMatrixLayout(makeSeason(17), true);
    expect(boundary17.denseGrid).toBe(true);
    expect(boundary17.cellMinPx).toBe(14);
    expect(boundary17.stickyAction).toBe(false);

    const boundary26 = computeMatrixLayout(makeSeason(26), true);
    expect(boundary26.cellMinPx).toBe(14);
    expect(boundary26.stickyAction).toBe(false);

    const boundary27 = computeMatrixLayout(makeSeason(27), true);
    expect(boundary27.cellMinPx).toBe(12);
    expect(boundary27.stickyAction).toBe(true);
  });
});
