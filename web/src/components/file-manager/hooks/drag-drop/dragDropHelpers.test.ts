import { describe, expect, it } from 'vitest';
import { makeFmEntry, makeMedium } from '../../../../test/fixtures';
import type { FmDragPayload } from '../../fileManagerTypes';
import {
  buildAllowedDropHighlight,
  buildDragPayload,
  buildForbiddenDropHighlight,
  buildTransferParticipants,
  evaluateDropTarget,
  READ_ONLY_DROP_REASON,
} from './dragDropHelpers';

const localMedium = makeMedium({
  id: 'local:/data/strm',
  medium: 'local',
  drive_id: '',
  root_path: '/data/strm',
  read_only: false,
});

const gdriveMedium = makeMedium({
  id: 'gdrive:drv-1',
  medium: 'gdrive',
  group: 'gdrive',
  drive_id: 'drv-1',
  root_path: '/',
  read_only: false,
});

describe('dragDropHelpers', () => {
  it('builds FmDragPayload from pane state and dragged entries', () => {
    const file = makeFmEntry({
      id: 'f-1',
      name: 'Dune.mkv',
      path: '/data/Dune.mkv',
      is_dir: false,
    });
    const dir = makeFmEntry({
      id: 'd-1',
      name: 'Extras',
      path: '/data/Extras',
      is_dir: true,
      media_kind: 'folder',
    });

    expect(buildDragPayload('left', localMedium, '/data', true, [file, dir])).toEqual({
      srcPaneId: 'left',
      srcMedium: 'local',
      srcDriveId: '',
      srcPath: '/data',
      srcReadOnly: true,
      items: [
        { id: 'f-1', name: 'Dune.mkv', path: '/data/Dune.mkv', is_dir: false },
        { id: 'd-1', name: 'Extras', path: '/data/Extras', is_dir: true },
      ],
    });
  });

  it('evaluates drop targets for null state, read-only targets, and trailing-slash folder guards', () => {
    const payload: FmDragPayload = {
      srcPaneId: 'left',
      srcMedium: 'local',
      srcDriveId: '',
      srcPath: '/data/Movies',
      srcReadOnly: false,
      items: [{ id: 'dir-1', name: 'SciFi', path: '/data/Movies/SciFi/', is_dir: true }],
    };

    expect(evaluateDropTarget(null, localMedium, false, '/data/Other', 'other')).toEqual({
      allowed: false,
    });
    expect(evaluateDropTarget(payload, null, false, '/data/Other', 'other')).toEqual({
      allowed: false,
    });
    expect(evaluateDropTarget(payload, localMedium, true, '/data/Other', 'other')).toEqual({
      allowed: false,
      reason: READ_ONLY_DROP_REASON,
    });
    expect(
      evaluateDropTarget(payload, localMedium, false, '/data/Movies/SciFi/Sub', 'sub-id')
    ).toEqual({ allowed: false });
    expect(
      evaluateDropTarget(payload, gdriveMedium, false, '/data/Movies/SciFi/Sub', 'sub-id')
    ).toEqual({ allowed: true });
  });

  it('builds allowed and forbidden drop highlight labels for same-store and cross-store actions', () => {
    expect(buildForbiddenDropHighlight('pane:ro', READ_ONLY_DROP_REASON)).toEqual({
      targetKey: 'pane:ro',
      label: READ_ONLY_DROP_REASON,
      action: 'copy',
      sameStore: false,
      forbidden: true,
    });

    expect(buildAllowedDropHighlight('row:1', '/Target', 2, 'move', true)).toEqual({
      targetKey: 'row:1',
      label: '移动 2 项到 /Target（按住 Ctrl 改为复制）',
      action: 'move',
      sameStore: true,
    });
    expect(buildAllowedDropHighlight('row:1', '/Target', 2, 'copy', true).label).toBe(
      '复制 2 项到 /Target（松手将复制）'
    );
    expect(buildAllowedDropHighlight('row:1', '/Target', 1, 'copy', false).label).toBe(
      '复制 1 项到 /Target（按住 Shift 改为移动）'
    );
    expect(buildAllowedDropHighlight('row:1', '/Target', 1, 'move', false).label).toBe(
      '移动 1 项到 /Target（松手将移动）'
    );
  });

  it('builds transfer source and destination participants', () => {
    const payload: FmDragPayload = {
      srcPaneId: 'left',
      srcMedium: 'local',
      srcDriveId: '',
      srcPath: '/data/Movies',
      srcReadOnly: false,
      items: [
        { id: '1', name: 'A.mkv', path: '/data/Movies/A.mkv', is_dir: false },
        { id: '2', name: 'B.mkv', path: '/data/Movies/B.mkv', is_dir: false },
      ],
    };

    expect(buildTransferParticipants(payload, gdriveMedium, '/Archive', 'gd-1')).toEqual({
      src: { medium: 'local', drive_id: '', item_ids: ['1', '2'] },
      dst: { medium: 'gdrive', drive_id: 'drv-1', path: '/Archive', folder_id: 'gd-1' },
    });
  });
});
