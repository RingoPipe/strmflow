import React from 'react';
import { act, renderHook, waitFor } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import { ConfirmProvider } from '../../ui/ConfirmDialog';
import {
  installFetchRouter,
  makeFmEntry,
  makeMedium,
  type MockRouteHandler,
} from '../../../test/fixtures';
import type { FmEntry, FmListResp } from '../../../types/filemanager';
import type { FilePaneProps } from '../fileManagerTypes';
import { compareFmEntries, useFilePaneState } from './useFilePaneState';

function wrapper({ children }: { children: React.ReactNode }) {
  return React.createElement(ConfirmProvider, null, children);
}

function makeListing(entries: FmEntry[], overrides: Partial<FmListResp> = {}): FmListResp {
  return {
    medium: 'local',
    drive_id: '',
    current_path: '/data/strm/Movies',
    current_id: '/data/strm/Movies',
    source: 'local',
    read_only: false,
    breadcrumbs: [
      { id: '/data/strm', name: 'strm', path: '/data/strm' },
      { id: '/data/strm/Movies', name: 'Movies', path: '/data/strm/Movies' },
    ],
    entries,
    ...overrides,
  };
}

function makeProps(overrides: Partial<FilePaneProps> = {}): FilePaneProps {
  const localMedium = makeMedium({
    id: 'local:/data/strm',
    medium: 'local',
    group: 'local',
    root_path: '/data/strm',
  });
  return {
    paneId: 'left',
    paneLabel: '左侧面板',
    isActivePane: true,
    onActivatePane: vi.fn(),
    media: [localMedium],
    initialMediumId: localMedium.id,
    compact: false,
    peerLocation: null,
    dragPayload: null,
    onDragPayloadChange: vi.fn(),
    reloadSignal: 0,
    onLocationChange: vi.fn(),
    onAnyPaneShouldReload: vi.fn(),
    onMediaChanged: vi.fn().mockResolvedValue(undefined),
    onOpenAddRoot: vi.fn(),
    ...overrides,
  };
}

describe('compareFmEntries', () => {
  it('always sorts directories ahead of files regardless of sort key or direction', () => {
    const dir = makeFmEntry({ id: 'd1', name: 'Zebra', is_dir: true, size: 0, modified_time: 100 });
    const file = makeFmEntry({
      id: 'f1',
      name: 'Alpha.mkv',
      is_dir: false,
      size: 9999,
      modified_time: 9999,
    });

    expect(compareFmEntries(dir, file, 'name', true)).toBeLessThan(0);
    expect(compareFmEntries(dir, file, 'name', false)).toBeLessThan(0);
    expect(compareFmEntries(file, dir, 'size', false)).toBeGreaterThan(0);
    expect(compareFmEntries(file, dir, 'modified_time', true)).toBeGreaterThan(0);
  });

  it('sorts by name (numeric collator), size, and modified_time in ascending and descending order', () => {
    const f2 = makeFmEntry({ id: '2', name: 'Episode 2.mkv', size: 200, modified_time: 1000 });
    const f10 = makeFmEntry({ id: '10', name: 'Episode 10.mkv', size: 100, modified_time: 2000 });

    expect(compareFmEntries(f2, f10, 'name', true)).toBeLessThan(0);
    expect(compareFmEntries(f2, f10, 'name', false)).toBeGreaterThan(0);
    expect(compareFmEntries(f2, f10, 'size', true)).toBeGreaterThan(0);
    expect(compareFmEntries(f2, f10, 'size', false)).toBeLessThan(0);
    expect(compareFmEntries(f2, f10, 'modified_time', true)).toBeLessThan(0);
    expect(compareFmEntries(f2, f10, 'modified_time', false)).toBeGreaterThan(0);
  });
});

describe('useFilePaneState', () => {
  it('loads directory entries, supports local search filtering, kind filtering, and sorting toggles', async () => {
    const entries: FmEntry[] = [
      makeFmEntry({
        id: 'dir-1',
        name: 'Season 1',
        path: '/data/strm/Movies/Season 1',
        is_dir: true,
        media_kind: 'dir',
        size: 0,
        modified_time: 1700000100,
      }),
      makeFmEntry({
        id: 'f-b',
        name: 'Beta.strm',
        path: '/data/strm/Movies/Beta.strm',
        media_kind: 'strm',
        size: 512,
        modified_time: 1700000300,
      }),
      makeFmEntry({
        id: 'f-a',
        name: 'Alpha.mkv',
        path: '/data/strm/Movies/Alpha.mkv',
        media_kind: 'video',
        size: 4096,
        modified_time: 1700000200,
      }),
    ];

    installFetchRouter({
      'GET /api/fm/list': () => makeListing(entries),
    });

    const { result } = renderHook(() => useFilePaneState(makeProps()), { wrapper });

    await waitFor(() => {
      expect(result.current.displayedEntries).toHaveLength(3);
    });

    // Default sort: directories first, then name ascending
    expect(result.current.displayedEntries.map((e) => e.name)).toEqual([
      'Season 1',
      'Alpha.mkv',
      'Beta.strm',
    ]);
    expect(result.current.entryCounts).toEqual({ total: 3, folders: 1, files: 2 });

    // Toggle sort to size (defaults to descending for non-name keys)
    act(() => {
      result.current.toggleSort('size');
    });
    expect(result.current.sortKey).toBe('size');
    expect(result.current.sortAsc).toBe(false);
    expect(result.current.displayedEntries.map((e) => e.name)).toEqual([
      'Season 1',
      'Alpha.mkv',
      'Beta.strm',
    ]);

    // Toggle size again -> ascending
    act(() => {
      result.current.toggleSort('size');
    });
    expect(result.current.sortAsc).toBe(true);
    expect(result.current.displayedEntries.map((e) => e.name)).toEqual([
      'Season 1',
      'Beta.strm',
      'Alpha.mkv',
    ]);

    // Filter by kindFilter
    act(() => {
      result.current.setKindFilter('strm');
    });
    expect(result.current.displayedEntries.map((e) => e.name)).toEqual(['Beta.strm']);

    // Clear kindFilter and filter via local searchInput
    act(() => {
      result.current.setKindFilter('all');
      result.current.setSearchInput('alpha');
    });
    await waitFor(() => {
      expect(result.current.displayedEntries.map((e) => e.name)).toEqual(['Alpha.mkv']);
    });
  });

  it('handles single click, ctrl toggle, shift-range selection, and select-all', async () => {
    const entries: FmEntry[] = [
      makeFmEntry({ id: 'e1', name: 'A.mkv', path: '/data/strm/A.mkv' }),
      makeFmEntry({ id: 'e2', name: 'B.mkv', path: '/data/strm/B.mkv' }),
      makeFmEntry({ id: 'e3', name: 'C.mkv', path: '/data/strm/C.mkv' }),
      makeFmEntry({ id: 'e4', name: 'D.mkv', path: '/data/strm/D.mkv' }),
    ];

    installFetchRouter({
      'GET /api/fm/list': () => makeListing(entries),
    });

    const onActivatePane = vi.fn();
    const { result } = renderHook(() => useFilePaneState(makeProps({ onActivatePane })), {
      wrapper,
    });

    await waitFor(() => {
      expect(result.current.displayedEntries).toHaveLength(4);
    });

    // Plain click selects single item and sets anchor
    act(() => {
      result.current.handleRowSelect(0, entries[0], {
        ctrlKey: false,
        metaKey: false,
        shiftKey: false,
      });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1']);
    expect(onActivatePane).toHaveBeenCalled();

    // Shift-click selects contiguous range [0..2]
    act(() => {
      result.current.handleRowSelect(2, entries[2], {
        ctrlKey: false,
        metaKey: false,
        shiftKey: true,
      });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1', 'e2', 'e3']);
    expect(result.current.selectedItems.map((e) => e.id)).toEqual(['e1', 'e2', 'e3']);

    // Ctrl-click toggles an individual item
    act(() => {
      result.current.handleRowSelect(1, entries[1], {
        ctrlKey: true,
        metaKey: false,
        shiftKey: false,
      });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1', 'e3']);

    // Toggle select all selects everything, toggling again clears
    act(() => {
      result.current.toggleSelectAll();
    });
    expect(result.current.selectedIds.size).toBe(4);

    act(() => {
      result.current.toggleSelectAll();
    });
    expect(result.current.selectedIds.size).toBe(0);
  });

  it('tracks modal flags, directory/file open, parent navigation, and peer transfer eligibility', async () => {
    const dirEntry = makeFmEntry({
      id: 'sub-dir',
      name: 'SubFolder',
      path: '/data/strm/Movies/SubFolder',
      is_dir: true,
      media_kind: 'dir',
    });
    const fileEntry = makeFmEntry({
      id: 'file-1',
      name: 'Clip.strm',
      path: '/data/strm/Movies/Clip.strm',
      is_dir: false,
      media_kind: 'strm',
    });

    const listRequests: string[] = [];
    const routes: Record<string, MockRouteHandler> = {
      'GET /api/fm/list': (req) => {
        listRequests.push(req.url);
        return makeListing([dirEntry, fileEntry]);
      },
    };
    installFetchRouter(routes);

    const { result } = renderHook(
      () =>
        useFilePaneState(
          makeProps({
            peerLocation: {
              mediumId: 'local:/data/other',
              medium: 'local',
              driveId: '',
              path: '/data/other',
              folderId: '/data/other',
              readOnly: false,
            },
          })
        ),
      { wrapper }
    );

    await waitFor(() => {
      expect(result.current.displayedEntries).toHaveLength(2);
    });

    expect(result.current.suggestedLocalOutputDir).toBe('/data/other');
    expect(result.current.canTransferToPeer).toBe(false);

    // Selecting an item enables peer transfer
    act(() => {
      result.current.handleRowSelect(1, fileEntry, {
        ctrlKey: false,
        metaKey: false,
        shiftKey: false,
      });
    });
    expect(result.current.canTransferToPeer).toBe(true);

    // Opening a file sets previewTarget; handleStartRename sets renameTarget & renameDraft
    act(() => {
      result.current.handleOpenEntry(fileEntry);
    });
    expect(result.current.previewTarget?.id).toBe('file-1');

    act(() => {
      result.current.handleStartRename(fileEntry);
      result.current.setShowMkdir(true);
      result.current.setShowBatchRename(true);
      result.current.setTransferAction('copy');
      result.current.setShowSyncModal(true);
      result.current.setShowCompareStrm(true);
      result.current.setShowLocalOrganize(true);
    });
    expect(result.current.renameTarget?.id).toBe('file-1');
    expect(result.current.renameDraft).toBe('Clip.strm');
    expect(result.current.showMkdir).toBe(true);
    expect(result.current.showBatchRename).toBe(true);
    expect(result.current.transferAction).toBe('copy');
    expect(result.current.showSyncModal).toBe(true);
    expect(result.current.showCompareStrm).toBe(true);
    expect(result.current.showLocalOrganize).toBe(true);

    // Opening a directory and going to parent trigger fmList requests
    const countBefore = listRequests.length;
    act(() => {
      result.current.handleOpenEntry(dirEntry);
    });
    await waitFor(() => {
      expect(listRequests.length).toBeGreaterThan(countBefore);
    });
    expect(listRequests[listRequests.length - 1]).toContain(encodeURIComponent(dirEntry.path));

    const countBeforeParent = listRequests.length;
    act(() => {
      result.current.handleGoParent();
    });
    await waitFor(() => {
      expect(listRequests.length).toBeGreaterThan(countBeforeParent);
    });
    expect(listRequests[listRequests.length - 1]).toContain(encodeURIComponent('/data/strm'));
  });

  it('ignores open-entry when no medium is active and parent navigation at root breadcrumb', async () => {
    const fileEntry = makeFmEntry({
      id: 'file-root',
      name: 'Root.strm',
      path: '/data/strm/Root.strm',
      is_dir: false,
    });

    const listRequests: string[] = [];
    installFetchRouter({
      'GET /api/fm/list': (req) => {
        listRequests.push(req.url);
        return makeListing([fileEntry], {
          current_path: '/data/strm',
          current_id: '/data/strm',
          breadcrumbs: [{ id: '/data/strm', name: 'strm', path: '/data/strm' }],
        });
      },
    });

    const { result: emptyResult } = renderHook(
      () => useFilePaneState(makeProps({ media: [], initialMediumId: undefined })),
      { wrapper }
    );
    act(() => {
      emptyResult.current.handleOpenEntry(fileEntry);
      emptyResult.current.handleGoParent();
    });
    expect(emptyResult.current.previewTarget).toBeNull();

    const { result } = renderHook(() => useFilePaneState(makeProps()), { wrapper });
    await waitFor(() => {
      expect(result.current.displayedEntries).toHaveLength(1);
    });

    const countBefore = listRequests.length;
    act(() => {
      result.current.handleGoParent();
    });
    expect(listRequests.length).toBe(countBefore);
  });
});
