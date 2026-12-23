import { describe, expect, it } from 'vitest';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import {
  canTransferToPeerLocation,
  countFmEntries,
  filterAndSortFmEntries,
  getSuggestedLocalOutputDir,
  groupMediaByKind,
} from './filePaneEntries';

describe('filePaneEntries helpers', () => {
  it('filters by kind and local query and sorts directories ahead of files', () => {
    const entries = [
      makeFmEntry({
        id: 'f-2',
        name: 'Episode 10.mkv',
        path: '/Shows/Episode 10.mkv',
        media_kind: 'video',
      }),
      makeFmEntry({
        id: 'd-1',
        name: 'Extras',
        path: '/Shows/Extras',
        is_dir: true,
        media_kind: 'dir',
      }),
      makeFmEntry({
        id: 'f-1',
        name: 'Episode 2.mkv',
        path: '/Shows/Episode 2.mkv',
        media_kind: 'video',
      }),
      makeFmEntry({
        id: 's-1',
        name: 'Episode 1.strm',
        path: '/Shows/Episode 1.strm',
        media_kind: 'strm',
      }),
    ];

    expect(
      filterAndSortFmEntries(entries, {
        kindFilter: 'all',
        localQuery: '',
        sortKey: 'name',
        sortAsc: true,
      }).map((e) => e.id)
    ).toEqual(['d-1', 's-1', 'f-1', 'f-2']);

    expect(
      filterAndSortFmEntries(entries, {
        kindFilter: 'video',
        localQuery: 'episode 2',
        sortKey: 'name',
        sortAsc: true,
      }).map((e) => e.id)
    ).toEqual(['f-1']);
  });

  it('counts folders and files accurately', () => {
    const entries = [
      makeFmEntry({ id: 'd1', is_dir: true }),
      makeFmEntry({ id: 'f1', is_dir: false }),
      makeFmEntry({ id: 'f2', is_dir: false }),
    ];

    expect(countFmEntries(entries)).toEqual({ total: 3, folders: 1, files: 2 });
    expect(countFmEntries([])).toEqual({ total: 0, folders: 0, files: 0 });
  });

  it('groups media roots into local, mount, and gdrive buckets', () => {
    const local = makeMedium({ id: 'local:1', group: 'local', medium: 'local' });
    const mount = makeMedium({ id: 'mount:1', group: 'mount', medium: 'local' });
    const gdrive = makeMedium({ id: 'gdrive:1', group: 'gdrive', medium: 'gdrive' });

    expect(groupMediaByKind([local, mount, gdrive])).toEqual({
      localMedia: [local],
      mountMedia: [mount],
      gdriveMedia: [gdrive],
    });
  });

  it('computes peer transfer eligibility and suggested local output directory', () => {
    const active = makeMedium({ id: 'local:a', medium: 'local', drive_id: '' });
    const samePeer = {
      mediumId: 'local:a',
      medium: 'local' as const,
      driveId: '',
      path: '/data/a',
      folderId: '/data/a',
      readOnly: false,
    };
    const otherPeer = {
      ...samePeer,
      path: '/data/b',
      folderId: '/data/b',
    };
    const gdrivePeer = {
      mediumId: 'gdrive:1',
      medium: 'gdrive' as const,
      driveId: 'd1',
      path: '/Media',
      folderId: 'f1',
      readOnly: false,
    };

    expect(canTransferToPeerLocation(null, active, '/data/a', 1)).toBe(false);
    expect(canTransferToPeerLocation({ ...otherPeer, readOnly: true }, active, '/data/a', 1)).toBe(
      false
    );
    expect(canTransferToPeerLocation(otherPeer, active, '/data/a', 0)).toBe(false);
    expect(canTransferToPeerLocation(samePeer, active, '/data/a', 1)).toBe(false);
    expect(canTransferToPeerLocation(otherPeer, active, '/data/a', 1)).toBe(true);

    expect(getSuggestedLocalOutputDir(null)).toBeUndefined();
    expect(getSuggestedLocalOutputDir(gdrivePeer)).toBeUndefined();
    expect(getSuggestedLocalOutputDir(otherPeer)).toBe('/data/b');
  });
});
