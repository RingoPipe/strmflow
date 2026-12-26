import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { SeasonCatalogDetail } from '../../../types/mediaCatalog';
import { SeasonProgressSection } from './SeasonProgressSection';

function makeSeason(seasonNumber: number, name: string, ended = false): SeasonCatalogDetail {
  return {
    season_number: seasonNumber,
    season_name: name,
    folder_id: `sf-${seasonNumber}`,
    folder_name: name,
    expected_episodes: 12,
    aired_episodes: ended ? 12 : 4,
    season_ended: ended,
    latest_air_date: '2026-03-01',
    versions: [],
  };
}

describe('SeasonProgressSection', () => {
  it('supports keyboard ArrowRight, ArrowLeft, Home, and End navigation across seasons including Specials', () => {
    const seasons = [
      makeSeason(0, 'Specials', true),
      makeSeason(1, 'Season 1', true),
      makeSeason(2, 'Season 2', false),
    ];
    const onSelectSeason = vi.fn();

    render(
      <SeasonProgressSection
        seasons={seasons}
        activeSeason={1}
        currentSeason={seasons[1]}
        granularity="series"
        selectedVersionKey=""
        onSelectSeason={onSelectSeason}
        onSelectVersionForMigrate={vi.fn()}
        onMergeCluster={vi.fn().mockResolvedValue(undefined)}
      />
    );

    expect(screen.getByRole('group', { name: '选择剧季' })).toBeInTheDocument();
    const s0Btn = screen.getByRole('button', { name: 'Specials' });
    const s1Btn = screen.getByRole('button', { name: 'Season 1' });
    const s2Btn = screen.getByRole('button', { name: 'Season 2' });

    expect(s1Btn).toHaveAttribute('aria-pressed', 'true');
    expect(s0Btn).toHaveAttribute('aria-pressed', 'false');

    s1Btn.focus();
    fireEvent.keyDown(s1Btn, { key: 'ArrowRight' });
    expect(onSelectSeason).toHaveBeenLastCalledWith(2);
    expect(s2Btn).toHaveFocus();

    fireEvent.keyDown(s2Btn, { key: 'ArrowRight' });
    expect(onSelectSeason).toHaveBeenLastCalledWith(0);
    expect(s0Btn).toHaveFocus();

    fireEvent.keyDown(s0Btn, { key: 'ArrowLeft' });
    expect(onSelectSeason).toHaveBeenLastCalledWith(2);
    expect(s2Btn).toHaveFocus();

    fireEvent.keyDown(s2Btn, { key: 'Home' });
    expect(onSelectSeason).toHaveBeenLastCalledWith(0);
    expect(s0Btn).toHaveFocus();

    fireEvent.keyDown(s0Btn, { key: 'End' });
    expect(onSelectSeason).toHaveBeenLastCalledWith(2);
    expect(s2Btn).toHaveFocus();
  });

  it('ignores arrow keys for single-season shows and handles null currentSeason', () => {
    const onlySeason = makeSeason(1, 'Season 1', false);
    const onSelectSeason = vi.fn();

    render(
      <SeasonProgressSection
        seasons={[onlySeason]}
        activeSeason={1}
        currentSeason={null}
        granularity="series"
        selectedVersionKey=""
        onSelectSeason={onSelectSeason}
        onSelectVersionForMigrate={vi.fn()}
        onMergeCluster={vi.fn().mockResolvedValue(undefined)}
      />
    );

    const s1Btn = screen.getByRole('button', { name: 'Season 1' });
    fireEvent.keyDown(s1Btn, { key: 'ArrowRight' });
    expect(onSelectSeason).not.toHaveBeenCalled();
    expect(screen.queryByText(/尚未解析到可识别集号/)).not.toBeInTheDocument();
  });
});
