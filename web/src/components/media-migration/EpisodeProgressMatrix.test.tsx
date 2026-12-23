import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';
import { EpisodeProgressMatrix } from './EpisodeProgressMatrix';
import type { SeasonCatalogDetail } from '../../types/mediaCatalog';

describe('EpisodeProgressMatrix', () => {
  it('renders empty message when no versions detected', () => {
    const empty: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 12,
      aired_episodes: 10,
      season_ended: false,
      latest_air_date: '',
      versions: [],
    };
    render(<EpisodeProgressMatrix season={empty} />);
    expect(screen.getByText(/尚未解析到可识别集号/)).toBeInTheDocument();
  });

  it('renders three-state segmented cells, group metadata, and complete icon', () => {
    const season: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 3,
      aired_episodes: 2,
      season_ended: false,
      latest_air_date: '2026-04-01',
      versions: [
        {
          version_key: 'LoliHouse · 1080p',
          release_group: 'LoliHouse',
          quality: '1080p',
          language: '简繁特效',
          present_count: 1,
          expected_count: 3,
          aired_count: 2,
          complete: false,
          latest_modified_at: 1700000000,
          cells: [
            {
              episode: 1,
              state: 'present',
              file_name: 'Ep01.mkv',
              file_size: 1_500_000_000,
              air_date: '2026-01-01',
              ep_title: '开始',
            },
            {
              episode: 2,
              state: 'aired_missing',
              file_name: '',
              file_size: 0,
              air_date: '2026-01-08',
              ep_title: '第二话',
            },
            {
              episode: 3,
              state: 'unaired',
              file_name: '',
              file_size: 0,
              air_date: '2026-12-30',
              ep_title: '终章',
            },
          ],
        },
        {
          version_key: 'ANi · 1080p',
          release_group: 'ANi',
          quality: '1080p',
          language: '',
          present_count: 3,
          expected_count: 3,
          aired_count: 3,
          complete: true,
          latest_modified_at: 1700000000,
          cells: [
            {
              episode: 1,
              state: 'present',
              file_name: 'Ep01.mkv',
              file_size: 500_000_000,
              air_date: '2026-01-01',
              ep_title: '',
            },
            {
              episode: 2,
              state: 'present',
              file_name: 'Ep02.mkv',
              file_size: 2048,
              air_date: '2026-01-08',
              ep_title: '',
            },
            {
              episode: 3,
              state: 'present',
              file_name: 'Ep03.mkv',
              file_size: 0,
              air_date: '2026-01-15',
              ep_title: '',
            },
          ],
        },
      ],
    };

    render(<EpisodeProgressMatrix season={season} />);
    expect(screen.getByText('LoliHouse')).toBeInTheDocument();
    expect(screen.getByText('简繁特效')).toBeInTheDocument();
    expect(screen.getByText('ANi')).toBeInTheDocument();
    expect(screen.getByLabelText('已齐集')).toBeInTheDocument();
    expect(screen.getByLabelText('第 2 集: aired_missing')).toBeInTheDocument();
    expect(screen.getByLabelText('第 3 集: unaired')).toBeInTheDocument();
  });
});
