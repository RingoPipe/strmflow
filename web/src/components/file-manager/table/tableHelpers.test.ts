import { describe, expect, it } from 'vitest';
import { makeFmEntry } from '../../../test/fixtures';
import type { FmListResp } from '../../../types/filemanager';
import type { ContextMenuState, FmDragPayload } from '../fileManagerTypes';
import {
  computeVirtualPadding,
  estimateFilePaneRowSize,
  getEmptyStateMessage,
  getTableColSpan,
  isAllEntriesSelected,
  isContextMenuShortcut,
  isEntryContextMenuOpen,
  isExternalPaneDrag,
  resolveTableDisplayState,
} from './tableHelpers';

describe('tableHelpers', () => {
  it('resolves display state precedence consistently', () => {
    expect(
      resolveTableDisplayState({
        loading: true,
        isMissingRoot: true,
        hasActiveMedium: true,
        error: 'boom',
        displayedCount: 0,
      })
    ).toBe('loading');

    expect(
      resolveTableDisplayState({
        loading: false,
        isMissingRoot: true,
        hasActiveMedium: true,
        error: 'boom',
        displayedCount: 0,
      })
    ).toBe('missing-root');

    expect(
      resolveTableDisplayState({
        loading: false,
        isMissingRoot: true,
        hasActiveMedium: false,
        error: 'boom',
        displayedCount: 0,
      })
    ).toBe('error');

    expect(
      resolveTableDisplayState({
        loading: false,
        isMissingRoot: false,
        hasActiveMedium: true,
        error: '',
        displayedCount: 0,
      })
    ).toBe('empty');

    expect(
      resolveTableDisplayState({
        loading: true,
        isMissingRoot: false,
        hasActiveMedium: true,
        error: 'stale error',
        displayedCount: 3,
      })
    ).toBe('rows');
  });

  it('estimates row heights for mobile and desktop with or without subline', () => {
    expect(estimateFilePaneRowSize(true, false)).toBe(64);
    expect(estimateFilePaneRowSize(true, true)).toBe(80);
    expect(estimateFilePaneRowSize(false, false)).toBe(40);
    expect(estimateFilePaneRowSize(false, true)).toBe(52);
  });

  it('computes virtual top and bottom padding safely', () => {
    expect(computeVirtualPadding([], 1000)).toEqual({ paddingTop: 0, paddingBottom: 0 });
    expect(
      computeVirtualPadding(
        [
          { start: 120, end: 160 },
          { start: 160, end: 200 },
        ],
        500
      )
    ).toEqual({ paddingTop: 120, paddingBottom: 300 });
    expect(computeVirtualPadding([{ start: 0, end: 600 }], 500)).toEqual({
      paddingTop: 0,
      paddingBottom: 0,
    });
  });

  it('computes column span and select-all state', () => {
    expect(getTableColSpan(true)).toBe(4);
    expect(getTableColSpan(false)).toBe(5);
    expect(isAllEntriesSelected(0, 0)).toBe(false);
    expect(isAllEntriesSelected(3, 2)).toBe(false);
    expect(isAllEntriesSelected(3, 3)).toBe(true);
  });

  it('checks item context menu open state and keyboard shortcuts', () => {
    const targetEntry = makeFmEntry({ id: 'entry-1' });
    const itemMenu: ContextMenuState = { x: 10, y: 20, kind: 'item', targetEntry };
    const blankMenu: ContextMenuState = { x: 10, y: 20, kind: 'blank' };

    expect(isEntryContextMenuOpen(null, 'entry-1')).toBe(false);
    expect(isEntryContextMenuOpen(blankMenu, 'entry-1')).toBe(false);
    expect(isEntryContextMenuOpen(itemMenu, 'entry-2')).toBe(false);
    expect(isEntryContextMenuOpen(itemMenu, 'entry-1')).toBe(true);

    expect(isContextMenuShortcut({ shiftKey: true, key: 'F10' })).toBe(true);
    expect(isContextMenuShortcut({ shiftKey: false, key: 'ContextMenu' })).toBe(true);
    expect(isContextMenuShortcut({ shiftKey: false, key: 'F10' })).toBe(false);
    expect(isContextMenuShortcut({ shiftKey: false, key: 'Enter' })).toBe(false);
  });

  it('checks external pane drag eligibility and empty state messages', () => {
    const listing: FmListResp = {
      medium: 'local',
      drive_id: '',
      current_path: '/data',
      current_id: '/data',
      source: 'local',
      read_only: false,
      breadcrumbs: [],
      entries: [],
    };
    const payload: FmDragPayload = {
      srcPaneId: 'right',
      srcMedium: 'local',
      srcDriveId: '',
      srcPath: '/other',
      srcReadOnly: false,
      items: [{ id: '1', name: 'a.mkv', path: '/other/a.mkv', is_dir: false }],
    };

    expect(isExternalPaneDrag(null, payload, 'left')).toBe(false);
    expect(isExternalPaneDrag(listing, null, 'left')).toBe(false);
    expect(isExternalPaneDrag(listing, payload, 'right')).toBe(false);
    expect(isExternalPaneDrag(listing, payload, 'left')).toBe(true);

    expect(getEmptyStateMessage('matrix', 'desktop')).toBe('没有匹配的文件或文件夹');
    expect(getEmptyStateMessage('  matrix  ', 'mobile')).toBe('没有匹配的文件或文件夹');
    expect(getEmptyStateMessage('   ', 'desktop')).toBe('当前目录为空（右键可新建文件夹）');
    expect(getEmptyStateMessage('', 'mobile')).toBe('当前目录为空');
  });
});
