import { describe, expect, it } from 'vitest';
import { makeFmEntry } from '../../../test/fixtures';
import type { PaneLocation } from '../fileManagerTypes';
import {
  buildPeerTransferTarget,
  canDirectDownloadEntries,
  getSelectionDockLabel,
} from './selectionBarHelpers';

describe('selectionBarHelpers', () => {
  it('allows direct download only for 1 to 5 non-directory entries', () => {
    const file = makeFmEntry({ id: 'f1', name: 'One.mkv', is_dir: false });
    const dir = makeFmEntry({ id: 'd1', name: 'Movies', is_dir: true });

    expect(canDirectDownloadEntries([])).toBe(false);
    expect(canDirectDownloadEntries([file])).toBe(true);
    expect(
      canDirectDownloadEntries(
        Array.from({ length: 5 }, (_, idx) => makeFmEntry({ id: `f${idx}`, is_dir: false }))
      )
    ).toBe(true);
    expect(
      canDirectDownloadEntries(
        Array.from({ length: 6 }, (_, idx) => makeFmEntry({ id: `f${idx}`, is_dir: false }))
      )
    ).toBe(false);
    expect(canDirectDownloadEntries([file, dir])).toBe(false);
  });

  it('builds accessible dock labels with optional pane prefix', () => {
    expect(getSelectionDockLabel()).toBe('已选文件批量操作');
    expect(getSelectionDockLabel('')).toBe('已选文件批量操作');
    expect(getSelectionDockLabel('左侧面板')).toBe('左侧面板已选文件批量操作');
  });

  it('maps PaneLocation into peer transfer target payload', () => {
    const peerLocation: PaneLocation = {
      mediumId: 'gdrive:drive-1',
      medium: 'gdrive',
      driveId: 'drive-1',
      path: '/Movies',
      folderId: 'folder-42',
      readOnly: false,
    };

    expect(buildPeerTransferTarget(peerLocation)).toEqual({
      medium: 'gdrive',
      drive_id: 'drive-1',
      path: '/Movies',
      folder_id: 'folder-42',
    });
  });
});
