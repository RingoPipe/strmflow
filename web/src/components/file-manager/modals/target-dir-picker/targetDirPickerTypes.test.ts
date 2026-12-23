import { describe, expect, it } from 'vitest';
import { makeMedium } from '../../../../test/fixtures';
import type { FmListResp } from '../../../../types/filemanager';
import { isListingForMedium, resolveInitialMediumId } from './targetDirPickerTypes';

function makeListing(overrides: Partial<FmListResp> = {}): FmListResp {
  return {
    medium: 'local',
    drive_id: '',
    current_path: '/data',
    current_id: '',
    source: 'local',
    read_only: false,
    account_name: '',
    breadcrumbs: [],
    entries: [],
    ...overrides,
  };
}

describe('targetDirPickerTypes helpers', () => {
  it('prefers writable initialMediumId, then first writable, then first medium, then empty', () => {
    const readOnly = makeMedium({ id: 'ro', read_only: true });
    const writableA = makeMedium({ id: 'rw-a', read_only: false });
    const writableB = makeMedium({ id: 'rw-b', read_only: false });

    expect(resolveInitialMediumId([readOnly, writableA, writableB], 'rw-b')).toBe('rw-b');
    expect(resolveInitialMediumId([readOnly, writableA, writableB], 'ro')).toBe('rw-a');
    expect(resolveInitialMediumId([readOnly], 'ro')).toBe('ro');
    expect(resolveInitialMediumId([])).toBe('');
  });

  it('matches listing against active medium type and drive_id', () => {
    const local = makeMedium({ id: 'local', medium: 'local', drive_id: '' });
    const cloud = makeMedium({ id: 'gd-1', medium: 'gdrive', drive_id: 'drv-1' });

    expect(isListingForMedium(undefined, makeListing())).toBe(false);
    expect(isListingForMedium(local, null)).toBe(false);
    expect(isListingForMedium(local, makeListing({ medium: 'local', drive_id: '' }))).toBe(true);
    expect(isListingForMedium(cloud, makeListing({ medium: 'gdrive', drive_id: 'drv-1' }))).toBe(
      true
    );
    expect(isListingForMedium(cloud, makeListing({ medium: 'gdrive', drive_id: 'drv-2' }))).toBe(
      false
    );
    expect(isListingForMedium(cloud, makeListing({ medium: 'local', drive_id: '' }))).toBe(false);
  });
});
