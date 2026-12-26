import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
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

  it('supports quick single-version selection and mergeable cluster normalization', async () => {
    const onSelectVersion = vi.fn();
    const onMerge = vi.fn().mockResolvedValue(undefined);
    const season: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 2,
      aired_episodes: 2,
      season_ended: true,
      latest_air_date: '2026-04-01',
      versions: [
        {
          version_key: 'A&B · 1080p',
          release_group: 'A&B',
          quality: '1080p',
          language: '',
          present_count: 1,
          expected_count: 2,
          aired_count: 2,
          complete: false,
          latest_modified_at: 1700000000,
          file_ids: ['f1'],
          cells: [
            {
              episode: 1,
              state: 'present',
              file_id: 'f1',
              file_name: 'E01 A&B.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
            {
              episode: 2,
              state: 'aired_missing',
              file_name: '',
              file_size: 0,
              air_date: '',
              ep_title: '',
            },
          ],
        },
        {
          version_key: 'A@B · 1080p',
          release_group: 'A@B',
          quality: '1080p',
          language: '',
          present_count: 1,
          expected_count: 2,
          aired_count: 2,
          complete: false,
          latest_modified_at: 1700000000,
          file_ids: ['f2'],
          cells: [
            {
              episode: 1,
              state: 'aired_missing',
              file_name: '',
              file_size: 0,
              air_date: '',
              ep_title: '',
            },
            {
              episode: 2,
              state: 'present',
              file_id: 'f2',
              file_name: 'E02 A@B.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
          ],
        },
      ],
      mergeable_clusters: [
        {
          cluster_id: 'c1',
          season_number: 1,
          quality: '1080p',
          member_version_keys: ['A&B · 1080p', 'A@B · 1080p'],
          member_release_groups: ['A&B', 'A@B'],
          member_file_ids: ['f1', 'f2'],
          is_complementary: true,
          combined_episode_count: 2,
          suggested_release_group: 'A&B',
        },
      ],
    };

    render(
      <EpisodeProgressMatrix
        season={season}
        selectedVersionKey="A&B · 1080p"
        onSelectVersionForMigrate={onSelectVersion}
        onMergeCluster={onMerge}
      />
    );

    const quickBtns = screen.getAllByText('仅迁此版');
    fireEvent.click(quickBtns[1]);
    expect(onSelectVersion).toHaveBeenCalledWith('A@B · 1080p');

    fireEvent.change(screen.getByLabelText('选择合并目标制作组'), {
      target: { value: '__custom__' },
    });
    fireEvent.change(screen.getByLabelText('自定义合并制作组名称'), {
      target: { value: 'A+B' },
    });
    fireEvent.click(screen.getByText('就地规范合并'));
    await waitFor(() => expect(onMerge).toHaveBeenCalledWith(expect.any(Object), 'A+B'));

    fireEvent.click(screen.getByText('暂不处理'));
    expect(screen.queryByText(/检测到连接词不一致/)).not.toBeInTheDocument();
  });

  it('renders 28-episode season with dense grid and non-wrapping sticky quick-migrate button', () => {
    const cells = Array.from({ length: 28 }, (_, i) => ({
      episode: i + 1,
      state: (i < 24 ? 'present' : 'aired_missing') as 'present' | 'aired_missing',
      file_id: i < 24 ? `f${i + 1}` : '',
      file_name: i < 24 ? `E${i + 1}.mkv` : '',
      file_size: 1024,
      air_date: '',
      ep_title: '',
    }));
    const longSeason: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 28,
      aired_episodes: 28,
      season_ended: true,
      latest_air_date: '',
      versions: [
        {
          version_key: 'ADE · 1080p',
          release_group: 'ADE',
          quality: '1080p',
          language: '',
          present_count: 24,
          expected_count: 28,
          aired_count: 28,
          complete: false,
          latest_modified_at: 1700000000,
          file_ids: ['f1'],
          cells,
        },
      ],
    };

    render(<EpisodeProgressMatrix season={longSeason} onSelectVersionForMigrate={vi.fn()} />);
    const btn = screen.getByRole('button', { name: '仅迁此版' });
    expect(btn).toHaveClass('whitespace-nowrap');
    expect(screen.getByText('28')).toBeInTheDocument();
  });

  it('handles non-complementary read-only clusters, default suggested merge, and pending merge state', async () => {
    let resolveMerge: () => void = () => {};
    const onMerge = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveMerge = resolve;
        })
    );
    const season: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 2,
      aired_episodes: 2,
      season_ended: true,
      latest_air_date: '',
      versions: [
        {
          version_key: 'A&B · 1080p',
          release_group: 'A&B',
          quality: '1080p',
          language: '',
          present_count: 2,
          expected_count: 2,
          aired_count: 2,
          complete: true,
          latest_modified_at: 1700000000,
          file_ids: ['f1', 'f2'],
          cells: [
            {
              episode: 1,
              state: 'present',
              file_id: 'f1',
              file_name: 'E01.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
            {
              episode: 2,
              state: 'present',
              file_id: 'f2',
              file_name: 'E02.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
          ],
        },
      ],
      mergeable_clusters: [
        {
          cluster_id: 'c-non-comp',
          season_number: 1,
          quality: '1080p',
          member_version_keys: ['A&B · 1080p', 'A+B · 1080p'],
          member_release_groups: ['A&B', 'A+B'],
          member_file_ids: ['f1', 'f2'],
          is_complementary: false,
          combined_episode_count: 2,
          suggested_release_group: 'A&B',
        },
      ],
    };

    const { rerender } = render(<EpisodeProgressMatrix season={season} />);
    expect(screen.getByText('合并后 2 集')).toBeInTheDocument();
    expect(screen.queryByText(/集数互补/)).not.toBeInTheDocument();
    expect(screen.queryByText('就地规范合并')).not.toBeInTheDocument();

    rerender(<EpisodeProgressMatrix season={season} onMergeCluster={onMerge} />);

    fireEvent.change(screen.getByLabelText('选择合并目标制作组'), {
      target: { value: '__custom__' },
    });
    fireEvent.change(screen.getByLabelText('自定义合并制作组名称'), {
      target: { value: '   ' },
    });
    expect(screen.getByRole('button', { name: '就地规范合并' })).toBeDisabled();

    fireEvent.change(screen.getByLabelText('选择合并目标制作组'), {
      target: { value: 'A&B' },
    });
    const mergeBtn = screen.getByRole('button', { name: '就地规范合并' });
    fireEvent.click(mergeBtn);

    expect(onMerge).toHaveBeenCalledWith(
      expect.objectContaining({ cluster_id: 'c-non-comp' }),
      'A&B'
    );
    expect(mergeBtn).toBeDisabled();

    resolveMerge();
    await waitFor(() => expect(mergeBtn).not.toBeDisabled());
  });

  it('supports WAI-ARIA grid roles and roving tabindex keyboard navigation across multi-version rows', () => {
    const season: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 3,
      aired_episodes: 3,
      season_ended: true,
      latest_air_date: '2026-03-01',
      versions: [
        {
          version_key: 'GrpA · 1080p',
          release_group: 'GrpA',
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
              file_name: 'A01.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
            {
              episode: 2,
              state: 'present',
              file_name: 'A02.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
            {
              episode: 3,
              state: 'present',
              file_name: 'A03.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
          ],
        },
        {
          version_key: 'GrpB · 1080p',
          release_group: 'GrpB',
          quality: '1080p',
          language: '',
          present_count: 1,
          expected_count: 3,
          aired_count: 3,
          complete: false,
          latest_modified_at: 1700000000,
          cells: [
            {
              episode: 1,
              state: 'present',
              file_name: 'B01.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
            {
              episode: 2,
              state: 'aired_missing',
              file_name: '',
              file_size: 0,
              air_date: '',
              ep_title: '',
            },
          ],
        },
      ],
    };

    render(
      <EpisodeProgressMatrix
        season={season}
        selectedVersionKey="GrpA · 1080p"
        onSelectVersionForMigrate={vi.fn()}
      />
    );

    const grid = screen.getByRole('grid', { name: 'Season 1 多版本分集进度矩阵' });
    expect(grid).toBeInTheDocument();
    expect(screen.getAllByRole('row')).toHaveLength(3);
    expect(screen.getAllByRole('rowheader')).toHaveLength(2);

    const quickBtns = screen.getAllByRole('button', { name: '仅迁此版' });
    expect(quickBtns[0]).toHaveAttribute('aria-pressed', 'true');
    expect(quickBtns[1]).toHaveAttribute('aria-pressed', 'false');

    const epCells = screen.getAllByLabelText(/第 \d+ 集:/);
    expect(epCells[0]).toHaveAttribute('tabindex', '0');
    expect(epCells[1]).toHaveAttribute('tabindex', '-1');

    act(() => {
      epCells[0].focus();
    });
    fireEvent.keyDown(epCells[0], { key: 'ArrowRight' });
    expect(epCells[1]).toHaveFocus();
    expect(epCells[1]).toHaveAttribute('tabindex', '0');

    fireEvent.keyDown(epCells[1], { key: 'End' });
    expect(epCells[2]).toHaveFocus();

    fireEvent.keyDown(epCells[2], { key: 'ArrowDown' });
    expect(epCells[4]).toHaveFocus();

    fireEvent.keyDown(epCells[4], { key: 'Home' });
    expect(epCells[3]).toHaveFocus();

    fireEvent.keyDown(epCells[3], { key: 'ArrowUp' });
    expect(epCells[0]).toHaveFocus();

    fireEvent.keyDown(epCells[0], { key: 'ArrowLeft' });
    expect(epCells[0]).toHaveFocus();
  });

  it('submits custom cluster merge on Enter key and safely cleans up if unmounted mid-merge', async () => {
    let resolveMerge: () => void = () => {};
    const onMerge = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveMerge = resolve;
        })
    );
    const season: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 1,
      aired_episodes: 1,
      season_ended: true,
      latest_air_date: '',
      versions: [
        {
          version_key: 'A&B · 1080p',
          release_group: 'A&B',
          quality: '1080p',
          language: '',
          present_count: 1,
          expected_count: 1,
          aired_count: 1,
          complete: true,
          latest_modified_at: 1700000000,
          cells: [
            {
              episode: 1,
              state: 'present',
              file_name: 'E01.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
          ],
        },
      ],
      mergeable_clusters: [
        {
          cluster_id: 'c-enter',
          season_number: 1,
          quality: '1080p',
          member_version_keys: ['A&B · 1080p', 'A+B · 1080p'],
          member_release_groups: ['A&B', 'A+B'],
          member_file_ids: ['f1'],
          is_complementary: true,
          combined_episode_count: 1,
          suggested_release_group: 'A&B',
        },
      ],
    };

    const { unmount } = render(<EpisodeProgressMatrix season={season} onMergeCluster={onMerge} />);
    expect(screen.getByRole('region', { name: '同源版本合并建议' })).toBeInTheDocument();

    fireEvent.change(screen.getByLabelText('选择合并目标制作组'), {
      target: { value: '__custom__' },
    });
    const customInput = screen.getByLabelText('自定义合并制作组名称');
    fireEvent.keyDown(customInput, { key: 'Enter' });
    expect(onMerge).not.toHaveBeenCalled();

    fireEvent.change(customInput, { target: { value: 'NormalizedGrp' } });
    fireEvent.keyDown(customInput, { key: 'Enter' });
    expect(onMerge).toHaveBeenCalledTimes(1);
    expect(onMerge).toHaveBeenCalledWith(
      expect.objectContaining({ cluster_id: 'c-enter' }),
      'NormalizedGrp'
    );

    unmount();
    resolveMerge();
    await Promise.resolve();
  });

  it('renders honest local-only summary and hides official complete icon when groupingMode is local', () => {
    const season: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 12,
      aired_episodes: 12,
      season_ended: false,
      latest_air_date: '',
      versions: [
        {
          version_key: 'LINETV@ADWeb · 1080p',
          release_group: 'LINETV@ADWeb',
          quality: '1080p',
          language: '',
          present_count: 12,
          expected_count: 12,
          aired_count: 12,
          complete: true,
          latest_modified_at: 1700000000,
          cells: [
            {
              episode: 1,
              state: 'present',
              file_name: 'E01.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
          ],
        },
      ],
    };

    render(<EpisodeProgressMatrix season={season} groupingMode="local" />);
    expect(screen.getByText(/本地已入库 12 集（未接入官方基准）/)).toBeInTheDocument();
    expect(screen.queryByText(/12\/12 集已播/)).not.toBeInTheDocument();
    expect(screen.queryByLabelText('已齐集')).not.toBeInTheDocument();
  });

  it('guards duplicate merge clicks, surfaces inline alert on merge rejection, and validates custom release group names', async () => {
    let rejectMerge: (err: Error) => void = () => {};
    const onMerge = vi.fn(
      () =>
        new Promise<void>((_resolve, reject) => {
          rejectMerge = reject;
        })
    );
    const season: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 1,
      aired_episodes: 1,
      season_ended: true,
      latest_air_date: '',
      versions: [
        {
          version_key: 'A&B · 1080p',
          release_group: 'A&B',
          quality: '1080p',
          language: '',
          present_count: 1,
          expected_count: 1,
          aired_count: 1,
          complete: true,
          latest_modified_at: 1700000000,
          cells: [
            {
              episode: 1,
              state: 'present',
              file_name: 'E01.mkv',
              file_size: 1024,
              air_date: '',
              ep_title: '',
            },
          ],
        },
      ],
      mergeable_clusters: [
        {
          cluster_id: 'c-err',
          season_number: 1,
          quality: '1080p',
          member_version_keys: ['A&B · 1080p', 'A+B · 1080p'],
          member_release_groups: ['A&B', 'A+B'],
          member_file_ids: ['f1'],
          is_complementary: true,
          combined_episode_count: 1,
          suggested_release_group: 'A&B',
        },
      ],
    };

    render(<EpisodeProgressMatrix season={season} onMergeCluster={onMerge} />);

    fireEvent.change(screen.getByLabelText('选择合并目标制作组'), {
      target: { value: '__custom__' },
    });
    const customInput = screen.getByLabelText('自定义合并制作组名称');
    fireEvent.change(customInput, { target: { value: 'Bad/Name' } });
    expect(customInput).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('alert')).toHaveTextContent('制作组名称不能包含路径分隔符、. 或 ..');
    expect(screen.getByRole('button', { name: '就地规范合并' })).toBeDisabled();

    fireEvent.change(screen.getByLabelText('选择合并目标制作组'), {
      target: { value: 'A&B' },
    });
    const mergeBtn = screen.getByRole('button', { name: '就地规范合并' });
    fireEvent.click(mergeBtn);
    fireEvent.click(mergeBtn);
    expect(onMerge).toHaveBeenCalledTimes(1);

    await act(async () => {
      rejectMerge(new Error('网盘重命名接口超时'));
      await Promise.resolve();
    });

    expect(await screen.findByRole('alert')).toHaveTextContent('网盘重命名接口超时');
    expect(mergeBtn).not.toBeDisabled();
  });

  it('announces focused cell details live, supports Ctrl+Home/Ctrl+End/PageUp/PageDown, and truncates oversized episode matrices safely', () => {
    const cells = Array.from({ length: 505 }, (_, i) => ({
      episode: i + 1,
      state: (i === 0 ? 'present' : 'aired_missing') as 'present' | 'aired_missing',
      file_name: i === 0 ? 'S01E01.mkv' : '',
      file_size: i === 0 ? 2048 : 0,
      air_date: '2026-01-01',
      ep_title: i === 0 ? '第一话' : '',
    }));
    const hugeSeason: SeasonCatalogDetail = {
      season_number: 1,
      season_name: 'Season 1',
      folder_id: 'sf1',
      folder_name: 'Season 1',
      expected_episodes: 505,
      aired_episodes: 505,
      season_ended: false,
      latest_air_date: '',
      versions: [
        {
          version_key: 'GrpA · 1080p',
          release_group: 'GrpA',
          quality: '1080p',
          language: '',
          present_count: 1,
          expected_count: 505,
          aired_count: 505,
          complete: false,
          latest_modified_at: 1700000000,
          cells,
        },
        {
          version_key: 'GrpB · 1080p',
          release_group: 'GrpB',
          quality: '1080p',
          language: '',
          present_count: 0,
          expected_count: 505,
          aired_count: 505,
          complete: false,
          latest_modified_at: 1700000000,
          cells: cells.slice(0, 20),
        },
      ],
    };

    const { container } = render(<EpisodeProgressMatrix season={hugeSeason} />);
    expect(screen.getByRole('note')).toHaveTextContent('仅展示前 500 集（已省略后续 5 集');

    const liveRegion = container.querySelector('[aria-live="polite"][aria-atomic="true"]');
    expect(liveRegion).toBeInTheDocument();
    expect(liveRegion).toHaveTextContent('');

    const epCells = screen.getAllByLabelText(/第 \d+ 集:/);
    expect(epCells).toHaveLength(520);

    act(() => {
      epCells[0].focus();
    });
    expect(liveRegion).toHaveTextContent(/GrpA · 第 1 集（已入库）/);

    fireEvent.keyDown(epCells[0], { key: 'PageDown' });
    expect(epCells[500]).toHaveFocus();

    fireEvent.keyDown(epCells[500], { key: 'PageUp' });
    expect(epCells[0]).toHaveFocus();

    fireEvent.keyDown(epCells[0], { key: 'End', ctrlKey: true });
    expect(epCells[519]).toHaveFocus();

    fireEvent.keyDown(epCells[519], { key: 'Home', ctrlKey: true });
    expect(epCells[0]).toHaveFocus();

    fireEvent.blur(epCells[0]);
    expect(liveRegion).toBeInTheDocument();
    expect(liveRegion).toHaveTextContent('');
  });
});
