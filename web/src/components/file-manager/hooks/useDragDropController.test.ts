import type React from 'react';
import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { FmEntry, FmListResp, FmStorageMedium } from '../../../types/filemanager';
import { makeFmEntry, makeMedium } from '../../../test/fixtures';
import type { FmDragPayload } from '../fileManagerTypes';
import { useDragDropController, type UseDragDropControllerParams } from './useDragDropController';
import { getToasts } from '../../../stores/toastStore';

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

const localListing: FmListResp = {
  medium: 'local',
  drive_id: '',
  current_path: '/data/strm/Movies',
  current_id: '/data/strm/Movies',
  source: 'local',
  read_only: false,
  breadcrumbs: [{ name: 'Movies', path: '/data/strm/Movies', id: '/data/strm/Movies' }],
  entries: [],
};

const folderEntry: FmEntry = makeFmEntry({
  id: '/data/strm/Movies/SciFi',
  name: 'SciFi',
  path: '/data/strm/Movies/SciFi',
  is_dir: true,
  media_kind: 'folder',
});

const fileEntry: FmEntry = makeFmEntry({
  id: '/data/strm/Movies/Dune.mkv',
  name: 'Dune.mkv',
  path: '/data/strm/Movies/Dune.mkv',
});

function createDragEvent(
  modifiers: Partial<{
    ctrlKey: boolean;
    altKey: boolean;
    metaKey: boolean;
    shiftKey: boolean;
  }> = {}
) {
  const dataTransfer = {
    effectAllowed: 'none',
    dropEffect: 'none',
    setData: vi.fn(),
  };
  return {
    preventDefault: vi.fn(),
    stopPropagation: vi.fn(),
    ctrlKey: false,
    altKey: false,
    metaKey: false,
    shiftKey: false,
    ...modifiers,
    dataTransfer,
  } as unknown as React.DragEvent & {
    preventDefault: ReturnType<typeof vi.fn>;
    stopPropagation: ReturnType<typeof vi.fn>;
    dataTransfer: { effectAllowed: string; dropEffect: string; setData: ReturnType<typeof vi.fn> };
  };
}

function setupDragDrop(overrides: Partial<UseDragDropControllerParams> = {}) {
  const onActivatePane = vi.fn();
  const setSelectedIds = vi.fn();
  const anchorIdxRef = { current: null as number | null };
  const onDragPayloadChange = vi.fn();
  const executeTransfer = vi.fn().mockResolvedValue(undefined);

  const initialProps: UseDragDropControllerParams = {
    paneId: 'left',
    onActivatePane,
    activeMedium: localMedium,
    listing: localListing,
    readOnly: false,
    busyAction: false,
    selectedIds: new Set<string>(),
    setSelectedIds,
    anchorIdxRef,
    selectedItems: [],
    dragPayload: null,
    onDragPayloadChange,
    executeTransfer,
    ...overrides,
  };

  const hook = renderHook((props: UseDragDropControllerParams) => useDragDropController(props), {
    initialProps,
  });

  return {
    ...hook,
    initialProps,
    onActivatePane,
    setSelectedIds,
    anchorIdxRef,
    onDragPayloadChange,
    executeTransfer,
  };
}

describe('useDragDropController', () => {
  it('blocks drag start when busy or missing medium/listing', () => {
    const { result, onDragPayloadChange } = setupDragDrop({ busyAction: true });
    const ev = createDragEvent();

    act(() => {
      result.current.handleRowDragStart(ev, 0, fileEntry);
    });

    expect(ev.preventDefault).toHaveBeenCalledTimes(1);
    expect(onDragPayloadChange).not.toHaveBeenCalled();
  });

  it('starts dragging an unselected item by selecting it, or drags all selected items when already selected', () => {
    // Unselected item -> replaces selection and drags that single item
    const single = setupDragDrop({ readOnly: false });
    const ev1 = createDragEvent();

    act(() => {
      single.result.current.handleRowDragStart(ev1, 2, fileEntry);
    });

    expect(single.onActivatePane).toHaveBeenCalledTimes(1);
    expect(single.setSelectedIds).toHaveBeenCalledWith(new Set([fileEntry.id]));
    expect(single.anchorIdxRef.current).toBe(2);
    expect(ev1.dataTransfer.effectAllowed).toBe('copyMove');
    expect(ev1.dataTransfer.setData).toHaveBeenCalledWith('text/plain', 'Dune.mkv');
    expect(single.onDragPayloadChange).toHaveBeenCalledWith({
      srcPaneId: 'left',
      srcMedium: 'local',
      srcDriveId: '',
      srcPath: '/data/strm/Movies',
      srcReadOnly: false,
      items: [{ id: fileEntry.id, name: 'Dune.mkv', path: fileEntry.path, is_dir: false }],
    });

    // Already-selected item in read-only pane -> drags all selected items with effectAllowed='copy'
    const multi = setupDragDrop({
      readOnly: true,
      selectedIds: new Set([folderEntry.id, fileEntry.id]),
      selectedItems: [folderEntry, fileEntry],
    });
    const ev2 = createDragEvent();

    act(() => {
      multi.result.current.handleRowDragStart(ev2, 0, folderEntry);
    });

    expect(multi.setSelectedIds).not.toHaveBeenCalled();
    expect(ev2.dataTransfer.effectAllowed).toBe('copy');
    expect(ev2.dataTransfer.setData).toHaveBeenCalledWith('text/plain', 'SciFi, Dune.mkv');
    expect(multi.onDragPayloadChange).toHaveBeenCalledWith(
      expect.objectContaining({
        srcReadOnly: true,
        items: [
          { id: folderEntry.id, name: 'SciFi', path: folderEntry.path, is_dir: true },
          { id: fileEntry.id, name: 'Dune.mkv', path: fileEntry.path, is_dir: false },
        ],
      })
    );
  });

  it('validates drop targets for read-only, same-path, self-folder, and descendant folder guards', () => {
    const payload: FmDragPayload = {
      srcPaneId: 'left',
      srcMedium: 'local',
      srcDriveId: '',
      srcPath: '/data/strm/Movies',
      srcReadOnly: false,
      items: [{ id: folderEntry.id, name: 'SciFi', path: '/data/strm/Movies/SciFi', is_dir: true }],
    };

    const { result, rerender, initialProps } = setupDragDrop({ dragPayload: payload });

    // Same directory as source -> disallowed
    expect(result.current.canDropOntoTarget('/data/strm/Movies', '/data/strm/Movies')).toEqual({
      allowed: false,
    });
    // Dropping folder onto itself -> disallowed
    expect(result.current.canDropOntoTarget('/data/strm/Movies/SciFi', folderEntry.id)).toEqual({
      allowed: false,
    });
    // Dropping folder into its own descendant -> disallowed
    expect(
      result.current.canDropOntoTarget(
        '/data/strm/Movies/SciFi/Nested',
        '/data/strm/Movies/SciFi/Nested'
      )
    ).toEqual({ allowed: false });
    // Sibling directory -> allowed
    expect(
      result.current.canDropOntoTarget('/data/strm/Movies/Drama', '/data/strm/Movies/Drama')
    ).toEqual({ allowed: true });

    // Read-only destination -> disallowed with reason
    rerender({ ...initialProps, dragPayload: payload, readOnly: true });
    expect(
      result.current.canDropOntoTarget('/data/strm/Movies/Drama', '/data/strm/Movies/Drama')
    ).toEqual({ allowed: false, reason: '目标网盘为只读，无法投放' });
  });

  it('updates dropHighlight on dragOver for move, Ctrl-copy, cross-store copy/Shift-move, and forbidden read-only target', () => {
    const payload: FmDragPayload = {
      srcPaneId: 'left',
      srcMedium: 'local',
      srcDriveId: '',
      srcPath: '/data/strm/Movies',
      srcReadOnly: false,
      items: [{ id: fileEntry.id, name: 'Dune.mkv', path: fileEntry.path, is_dir: false }],
    };

    const { result, rerender, initialProps } = setupDragDrop({ dragPayload: payload });

    // Same store default -> move
    const moveEv = createDragEvent();
    act(() => {
      result.current.handleDragOverTarget(
        moveEv,
        'row:drama',
        '/data/strm/Movies/Drama',
        '/data/strm/Movies/Drama'
      );
    });
    expect(moveEv.preventDefault).toHaveBeenCalled();
    expect(moveEv.dataTransfer.dropEffect).toBe('move');
    expect(result.current.dropHighlight).toMatchObject({
      targetKey: 'row:drama',
      action: 'move',
      sameStore: true,
    });

    // Same store + Ctrl -> copy
    const copyEv = createDragEvent({ ctrlKey: true });
    act(() => {
      result.current.handleDragOverTarget(
        copyEv,
        'row:drama',
        '/data/strm/Movies/Drama',
        '/data/strm/Movies/Drama'
      );
    });
    expect(copyEv.dataTransfer.dropEffect).toBe('copy');
    expect(result.current.dropHighlight).toMatchObject({
      targetKey: 'row:drama',
      action: 'copy',
      sameStore: true,
    });

    // clearDropHighlightForKey only clears matching key
    act(() => {
      result.current.clearDropHighlightForKey('row:other');
    });
    expect(result.current.dropHighlight?.targetKey).toBe('row:drama');

    act(() => {
      result.current.clearDropHighlightForKey('row:drama');
    });
    expect(result.current.dropHighlight).toBeNull();

    // Cross-store (local -> gdrive) defaults to copy, Shift switches to move
    rerender({ ...initialProps, activeMedium: gdriveMedium, dragPayload: payload });
    const crossCopyEv = createDragEvent();
    act(() => {
      result.current.handleDragOverTarget(crossCopyEv, 'pane:gd', '/Archive', 'gd-folder-1');
    });
    expect(crossCopyEv.dataTransfer.dropEffect).toBe('copy');
    expect(result.current.dropHighlight).toMatchObject({
      targetKey: 'pane:gd',
      action: 'copy',
      sameStore: false,
    });

    const crossMoveEv = createDragEvent({ shiftKey: true });
    act(() => {
      result.current.handleDragOverTarget(crossMoveEv, 'pane:gd', '/Archive', 'gd-folder-1');
    });
    expect(crossMoveEv.dataTransfer.dropEffect).toBe('move');
    expect(result.current.dropHighlight?.action).toBe('move');

    // Read-only target sets forbidden highlight
    rerender({ ...initialProps, activeMedium: gdriveMedium, dragPayload: payload, readOnly: true });
    const forbiddenEv = createDragEvent();
    act(() => {
      result.current.handleDragOverTarget(forbiddenEv, 'pane:ro', '/Archive', 'gd-folder-1');
    });
    expect(forbiddenEv.dataTransfer.dropEffect).toBe('none');
    expect(result.current.dropHighlight).toEqual({
      targetKey: 'pane:ro',
      label: '目标网盘为只读，无法投放',
      action: 'copy',
      sameStore: false,
      forbidden: true,
    });

    // Clearing dragPayload resets dropHighlight via effect
    rerender({ ...initialProps, activeMedium: gdriveMedium, dragPayload: null, readOnly: true });
    expect(result.current.dropHighlight).toBeNull();
  });

  it('executes transfer on valid drop, notifies on forbidden drop, and clears state on dragEnd', () => {
    const payload: FmDragPayload = {
      srcPaneId: 'left',
      srcMedium: 'local',
      srcDriveId: '',
      srcPath: '/data/strm/Movies',
      srcReadOnly: false,
      items: [{ id: fileEntry.id, name: 'Dune.mkv', path: fileEntry.path, is_dir: false }],
    };

    const { result, rerender, initialProps, executeTransfer, onDragPayloadChange } = setupDragDrop({
      activeMedium: gdriveMedium as FmStorageMedium,
      dragPayload: payload,
    });

    // Valid cross-store drop executes copy
    const dropEv = createDragEvent();
    act(() => {
      result.current.handleDropOnTarget(dropEv, '/Archive', 'gd-folder-1');
    });

    expect(dropEv.preventDefault).toHaveBeenCalled();
    expect(onDragPayloadChange).toHaveBeenCalledWith(null);
    expect(executeTransfer).toHaveBeenCalledWith(
      'copy',
      { medium: 'local', drive_id: '', item_ids: [fileEntry.id] },
      { medium: 'gdrive', drive_id: 'drv-1', path: '/Archive', folder_id: 'gd-folder-1' }
    );

    // Forbidden read-only drop notifies error without executing transfer
    executeTransfer.mockClear();
    rerender({ ...initialProps, activeMedium: gdriveMedium, dragPayload: payload, readOnly: true });
    act(() => {
      result.current.handleDropOnTarget(createDragEvent(), '/Archive', 'gd-folder-1');
    });
    expect(getToasts()).toContainEqual(
      expect.objectContaining({ type: 'error', text: '目标网盘为只读，无法投放' })
    );
    expect(executeTransfer).not.toHaveBeenCalled();

    // handleRowDragEnd clears drag payload and highlight
    onDragPayloadChange.mockClear();
    act(() => {
      result.current.handleRowDragEnd();
    });
    expect(onDragPayloadChange).toHaveBeenCalledWith(null);
    expect(result.current.dropHighlight).toBeNull();
  });

  it('no-ops dragOver and drop when dragPayload or activeMedium is missing, and stays silent on same-dir drop', () => {
    const noPayload = setupDragDrop({ dragPayload: null });
    const ev1 = createDragEvent();
    act(() => {
      noPayload.result.current.handleDragOverTarget(ev1, 'row:a', '/data/strm/A', '/data/strm/A');
      noPayload.result.current.handleDropOnTarget(ev1, '/data/strm/A', '/data/strm/A');
    });
    expect(ev1.preventDefault).not.toHaveBeenCalled();
    expect(noPayload.executeTransfer).not.toHaveBeenCalled();
    noPayload.unmount();

    const payload: FmDragPayload = {
      srcPaneId: 'left',
      srcMedium: 'local',
      srcDriveId: '',
      srcPath: '/data/strm/Movies',
      srcReadOnly: false,
      items: [{ id: fileEntry.id, name: 'Dune.mkv', path: fileEntry.path, is_dir: false }],
    };

    const noMedium = setupDragDrop({ activeMedium: null, dragPayload: payload });
    const ev2Over = createDragEvent();
    const ev2Drop = createDragEvent();
    act(() => {
      noMedium.result.current.handleDragOverTarget(
        ev2Over,
        'row:a',
        '/data/strm/A',
        '/data/strm/A'
      );
      noMedium.result.current.handleDropOnTarget(ev2Drop, '/data/strm/A', '/data/strm/A');
    });
    expect(ev2Over.preventDefault).not.toHaveBeenCalled();
    expect(ev2Drop.preventDefault).toHaveBeenCalledTimes(1);
    expect(noMedium.onDragPayloadChange).toHaveBeenCalledWith(null);
    expect(noMedium.executeTransfer).not.toHaveBeenCalled();
    noMedium.unmount();

    const sameDir = setupDragDrop({ dragPayload: payload });
    const toastCountBefore = getToasts().length;
    const ev3 = createDragEvent();
    act(() => {
      sameDir.result.current.handleDropOnTarget(ev3, '/data/strm/Movies', '/data/strm/Movies');
    });
    expect(ev3.preventDefault).toHaveBeenCalled();
    expect(sameDir.executeTransfer).not.toHaveBeenCalled();
    expect(getToasts().length).toBe(toastCountBefore);
    sameDir.unmount();
  });
});
