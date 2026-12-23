import { describe, expect, it } from 'vitest';
import { makeFmEntry, makeMedium } from '../../test/fixtures';
import {
  buildFmListRequest,
  filterDirectoriesByQuery,
  formatMediumOptionLabel,
  getSortedDirectories,
  resolveActiveMedium,
  selectPreferredMediumId,
} from './embyRefreshPathPickerHelpers';

const LOCAL_MEDIUM = makeMedium({
  id: 'local-strm',
  medium: 'local',
  drive_id: '',
  label: 'STRM 输出',
  subtitle: '/E',
  root_path: '/E',
});

const GDRIVE_MEDIUM = makeMedium({
  id: 'gd-anime',
  medium: 'gdrive',
  drive_id: 'drv-1',
  label: 'gdshare',
  subtitle: 'Team Drive',
  root_path: '/',
});

describe('embyRefreshPathPickerHelpers', () => {
  it('selects preferred medium id and resolves active medium', () => {
    expect(selectPreferredMediumId([], '')).toBe('');
    expect(selectPreferredMediumId([GDRIVE_MEDIUM, LOCAL_MEDIUM], '')).toBe('local-strm');
    expect(selectPreferredMediumId([GDRIVE_MEDIUM], '')).toBe('gd-anime');
    expect(selectPreferredMediumId([GDRIVE_MEDIUM, LOCAL_MEDIUM], 'gd-anime')).toBe('gd-anime');
    expect(selectPreferredMediumId([GDRIVE_MEDIUM, LOCAL_MEDIUM], 'deleted')).toBe('local-strm');

    expect(resolveActiveMedium([GDRIVE_MEDIUM, LOCAL_MEDIUM], 'local-strm')).toBe(LOCAL_MEDIUM);
    expect(resolveActiveMedium([GDRIVE_MEDIUM, LOCAL_MEDIUM], 'missing')).toBe(GDRIVE_MEDIUM);
    expect(resolveActiveMedium([], '')).toBeUndefined();
  });

  it('builds fmList requests for local and gdrive media', () => {
    expect(buildFmListRequest(LOCAL_MEDIUM)).toEqual({
      medium: 'local',
      drive_id: '',
      path: '/E',
      folder_id: '',
    });
    expect(buildFmListRequest(LOCAL_MEDIUM, '/E/Anime', 'ignored')).toEqual({
      medium: 'local',
      drive_id: '',
      path: '/E/Anime',
      folder_id: '',
    });
    expect(buildFmListRequest(GDRIVE_MEDIUM)).toEqual({
      medium: 'gdrive',
      drive_id: 'drv-1',
      path: '',
      folder_id: '',
    });
    expect(buildFmListRequest(GDRIVE_MEDIUM, '/ignored', 'fld-1')).toEqual({
      medium: 'gdrive',
      drive_id: 'drv-1',
      path: '',
      folder_id: 'fld-1',
    });
  });

  it('extracts sorted directories, filters by query, and formats option labels', () => {
    expect(getSortedDirectories(null)).toEqual([]);

    const sorted = getSortedDirectories({
      entries: [
        makeFmEntry({ id: 'f1', name: 'poster.jpg', path: '/E/poster.jpg', is_dir: false }),
        makeFmEntry({ id: 'd10', name: 'Season 10', path: '/E/Season 10', is_dir: true }),
        makeFmEntry({ id: 'd2', name: 'Season 2', path: '/E/Season 2', is_dir: true }),
      ],
    });
    expect(sorted.map((d) => d.name)).toEqual(['Season 2', 'Season 10']);

    expect(filterDirectoriesByQuery(sorted, '   ').map((d) => d.name)).toEqual([
      'Season 2',
      'Season 10',
    ]);
    expect(filterDirectoriesByQuery(sorted, 'season 10').map((d) => d.name)).toEqual(['Season 10']);

    expect(formatMediumOptionLabel(LOCAL_MEDIUM)).toBe('[本地] STRM 输出 (/E)');
    expect(formatMediumOptionLabel(GDRIVE_MEDIUM)).toBe('[网盘] gdshare (Team Drive)');
  });
});
