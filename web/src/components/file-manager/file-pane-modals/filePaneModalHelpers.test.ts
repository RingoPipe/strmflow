import { describe, expect, it } from 'vitest';
import type { FmListResp } from '../../../types/filemanager';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import type { PaneLocation } from '../fileManagerTypes';
import {
  resolveBatchRenameModalData,
  resolveCompareStrmModalData,
  resolveLocalOrganizeModalData,
  resolvePreviewModalData,
  resolveSyncCloudModalData,
  resolveTransferInitialMediumId,
  resolveTransferModalData,
  resolveTransferModalLabel,
} from './filePaneModalHelpers';

const localMedium = makeMedium({
  id: 'local:/data/strm',
  medium: 'local',
  group: 'local',
  drive_id: '',
});

const gdriveMedium = makeMedium({
  id: 'gdrive:drv-1',
  medium: 'gdrive',
  group: 'gdrive',
  drive_id: 'drv-1',
});

const entry = makeFmEntry({ id: 'item-1', name: 'Episode01.mkv', path: '/Movies/Episode01.mkv' });

const listing: FmListResp = {
  medium: 'gdrive',
  drive_id: 'drv-1',
  current_path: '/Movies',
  current_id: 'folder-movies',
  source: 'gdrive',
  read_only: false,
  breadcrumbs: [{ name: 'Movies', path: '/Movies', id: 'folder-movies' }],
  entries: [entry],
};

const peerLocation: PaneLocation = {
  mediumId: 'local:/data/archive',
  medium: 'local',
  driveId: '',
  path: '/data/archive',
  folderId: '/data/archive',
  readOnly: false,
};

describe('filePaneModalHelpers', () => {
  it('resolves preview modal data only when target and active medium are present', () => {
    expect(resolvePreviewModalData(null, localMedium)).toBeNull();
    expect(resolvePreviewModalData(entry, undefined)).toBeNull();
    expect(resolvePreviewModalData(entry, gdriveMedium)).toEqual({
      item: entry,
      medium: gdriveMedium,
    });
  });

  it('resolves batch rename modal data only when open with active medium and selection', () => {
    expect(resolveBatchRenameModalData(false, localMedium, [entry])).toBeNull();
    expect(resolveBatchRenameModalData(true, undefined, [entry])).toBeNull();
    expect(resolveBatchRenameModalData(true, localMedium, [])).toBeNull();
    expect(resolveBatchRenameModalData(true, gdriveMedium, [entry])).toEqual({
      medium: gdriveMedium,
      items: [entry],
    });
  });

  it('resolves transfer modal data, label, and initial medium id fallback', () => {
    expect(resolveTransferModalData(null, localMedium, [entry])).toBeNull();
    expect(resolveTransferModalData('move', undefined, [entry])).toBeNull();
    expect(resolveTransferModalData('copy', localMedium, [])).toBeNull();
    expect(resolveTransferModalData('move', gdriveMedium, [entry])).toEqual({
      action: 'move',
      medium: gdriveMedium,
      itemCount: 1,
      itemIds: ['item-1'],
    });

    expect(resolveTransferModalLabel('move')).toBe('移动项目到目标位置');
    expect(resolveTransferModalLabel('copy')).toBe('复制项目到目标位置');

    expect(resolveTransferInitialMediumId(peerLocation, gdriveMedium)).toBe('local:/data/archive');
    expect(resolveTransferInitialMediumId(null, gdriveMedium)).toBe('gdrive:drv-1');
  });

  it('resolves sync cloud modal data only for gdrive with non-empty selection', () => {
    expect(resolveSyncCloudModalData(false, gdriveMedium, true, [entry])).toBeNull();
    expect(resolveSyncCloudModalData(true, undefined, true, [entry])).toBeNull();
    expect(resolveSyncCloudModalData(true, localMedium, false, [entry])).toBeNull();
    expect(resolveSyncCloudModalData(true, gdriveMedium, true, [])).toBeNull();
    expect(resolveSyncCloudModalData(true, gdriveMedium, true, [entry])).toEqual({
      medium: gdriveMedium,
      items: [entry],
    });
  });

  it('resolves compare STRM modal data only for gdrive with an active listing', () => {
    expect(resolveCompareStrmModalData(false, gdriveMedium, true, listing)).toBeNull();
    expect(resolveCompareStrmModalData(true, undefined, true, listing)).toBeNull();
    expect(resolveCompareStrmModalData(true, localMedium, false, listing)).toBeNull();
    expect(resolveCompareStrmModalData(true, gdriveMedium, true, null)).toBeNull();
    expect(resolveCompareStrmModalData(true, gdriveMedium, true, listing)).toEqual({
      medium: gdriveMedium,
      listing,
    });
  });

  it('resolves local organize modal data only for non-gdrive with an active listing', () => {
    expect(resolveLocalOrganizeModalData(false, localMedium, false, listing)).toBeNull();
    expect(resolveLocalOrganizeModalData(true, undefined, false, listing)).toBeNull();
    expect(resolveLocalOrganizeModalData(true, gdriveMedium, true, listing)).toBeNull();
    expect(resolveLocalOrganizeModalData(true, localMedium, false, null)).toBeNull();
    expect(resolveLocalOrganizeModalData(true, localMedium, false, listing)).toEqual({
      listing,
    });
  });
});
