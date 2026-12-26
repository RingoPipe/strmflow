import { renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { FmEntry } from '../../../types/filemanager';
import { makeFmEntry } from '../../../test/fixtures';
import type { ContextMenuState } from '../fileManagerTypes';
import { useFilePaneKeyboard } from './useFilePaneKeyboard';

const entries: FmEntry[] = [
  makeFmEntry({ id: 'f1', name: 'One.mkv', path: '/data/strm/One.mkv' }),
  makeFmEntry({ id: 'f2', name: 'Two.mkv', path: '/data/strm/Two.mkv' }),
];

interface HarnessOverrides {
  isActivePane?: boolean;
  anyModalOpen?: boolean;
  displayedEntries?: FmEntry[];
  readOnly?: boolean;
  selectedItems?: FmEntry[];
  selectedIdsSize?: number;
  busyAction?: boolean;
  ctxMenu?: ContextMenuState | null;
}

function setupKeyboardHook(overrides: HarnessOverrides = {}) {
  const anchorIdxRef = { current: 1 as number | null };
  const setSelectedIds = vi.fn();
  const setRenameTarget = vi.fn();
  const setRenameDraft = vi.fn();
  const setRenameError = vi.fn();
  const closeContextMenu = vi.fn();
  const handleDelete = vi.fn().mockResolvedValue(undefined);

  const props = {
    isActivePane: true,
    anyModalOpen: false,
    displayedEntries: entries,
    readOnly: false,
    selectedItems: [entries[0]],
    selectedIdsSize: 1,
    busyAction: false,
    ctxMenu: null,
    anchorIdxRef,
    setSelectedIds,
    setRenameTarget,
    setRenameDraft,
    setRenameError,
    closeContextMenu,
    handleDelete,
    ...overrides,
  };

  const hook = renderHook(() => useFilePaneKeyboard(props));

  return {
    ...hook,
    anchorIdxRef,
    setSelectedIds,
    setRenameTarget,
    setRenameDraft,
    setRenameError,
    closeContextMenu,
    handleDelete,
  };
}

describe('useFilePaneKeyboard', () => {
  it('selects all displayed entries on Ctrl+A and Meta+A and updates anchor', () => {
    const { setSelectedIds, anchorIdxRef } = setupKeyboardHook();

    const ctrlEvent = new KeyboardEvent('keydown', {
      key: 'a',
      ctrlKey: true,
      cancelable: true,
    });
    window.dispatchEvent(ctrlEvent);

    expect(ctrlEvent.defaultPrevented).toBe(true);
    expect(setSelectedIds).toHaveBeenCalledWith(new Set(['f1', 'f2']));
    expect(anchorIdxRef.current).toBe(0);

    const metaEvent = new KeyboardEvent('keydown', {
      key: 'A',
      metaKey: true,
      cancelable: true,
    });
    window.dispatchEvent(metaEvent);

    expect(metaEvent.defaultPrevented).toBe(true);
    expect(setSelectedIds).toHaveBeenCalledTimes(2);
  });

  it('sets anchor to null on Ctrl+A when displayedEntries is empty', () => {
    const { setSelectedIds, anchorIdxRef } = setupKeyboardHook({ displayedEntries: [] });

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true }));

    expect(setSelectedIds).toHaveBeenCalledWith(new Set());
    expect(anchorIdxRef.current).toBeNull();
  });

  it('handles F2 rename only when writable and exactly one item is selected', () => {
    const writableSingle = setupKeyboardHook({ readOnly: false, selectedItems: [entries[0]] });
    const f2Event = new KeyboardEvent('keydown', { key: 'F2', cancelable: true });
    window.dispatchEvent(f2Event);

    expect(f2Event.defaultPrevented).toBe(true);
    expect(writableSingle.setRenameTarget).toHaveBeenCalledWith(entries[0]);
    expect(writableSingle.setRenameDraft).toHaveBeenCalledWith('One.mkv');
    writableSingle.unmount();

    // Multi-select does not trigger F2 rename
    const multi = setupKeyboardHook({ readOnly: false, selectedItems: entries });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', cancelable: true }));
    expect(multi.setRenameTarget).not.toHaveBeenCalled();
    multi.unmount();

    // Read-only pane does not trigger F2 rename
    const ro = setupKeyboardHook({ readOnly: true, selectedItems: [entries[0]] });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', cancelable: true }));
    expect(ro.setRenameTarget).not.toHaveBeenCalled();
    ro.unmount();
  });

  it('handles Delete shortcut only when writable, non-empty selection, and not busy', () => {
    const ready = setupKeyboardHook({
      readOnly: false,
      busyAction: false,
      selectedItems: entries,
    });
    const delEvent = new KeyboardEvent('keydown', { key: 'Delete', cancelable: true });
    window.dispatchEvent(delEvent);

    expect(delEvent.defaultPrevented).toBe(true);
    expect(ready.handleDelete).toHaveBeenCalledWith(entries);
    ready.unmount();

    // Busy pane ignores Delete
    const busy = setupKeyboardHook({ busyAction: true, selectedItems: entries });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete' }));
    expect(busy.handleDelete).not.toHaveBeenCalled();
    busy.unmount();

    // Read-only pane ignores Delete
    const ro = setupKeyboardHook({ readOnly: true, selectedItems: entries });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete' }));
    expect(ro.handleDelete).not.toHaveBeenCalled();
    ro.unmount();
  });

  it('handles Escape by closing context menu first, otherwise clearing selection', () => {
    const withMenu = setupKeyboardHook({
      ctxMenu: { x: 10, y: 20, kind: 'blank' },
      selectedIdsSize: 2,
    });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));

    expect(withMenu.closeContextMenu).toHaveBeenCalledWith(true);
    expect(withMenu.setSelectedIds).not.toHaveBeenCalled();
    withMenu.unmount();

    const withoutMenu = setupKeyboardHook({ ctxMenu: null, selectedIdsSize: 2 });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));

    expect(withoutMenu.closeContextMenu).not.toHaveBeenCalled();
    expect(withoutMenu.setSelectedIds).toHaveBeenCalledWith(new Set());
    expect(withoutMenu.anchorIdxRef.current).toBeNull();
    withoutMenu.unmount();
  });

  it('does not hijack shortcuts from text inputs, textareas, or selects, but allows checkboxes', () => {
    const { setSelectedIds, handleDelete } = setupKeyboardHook({ selectedItems: [entries[0]] });

    const textInput = document.createElement('input');
    textInput.type = 'text';
    const textarea = document.createElement('textarea');
    const select = document.createElement('select');
    const checkbox = document.createElement('input');
    checkbox.type = 'checkbox';
    document.body.append(textInput, textarea, select, checkbox);

    try {
      for (const el of [textInput, textarea, select]) {
        const ev = new KeyboardEvent('keydown', {
          key: 'a',
          ctrlKey: true,
          bubbles: true,
          cancelable: true,
        });
        el.dispatchEvent(ev);
        expect(ev.defaultPrevented).toBe(false);
      }
      expect(setSelectedIds).not.toHaveBeenCalled();

      // Checkbox input still allows pane shortcuts
      const checkboxDel = new KeyboardEvent('keydown', {
        key: 'Delete',
        bubbles: true,
        cancelable: true,
      });
      checkbox.dispatchEvent(checkboxDel);
      expect(checkboxDel.defaultPrevented).toBe(true);
      expect(handleDelete).toHaveBeenCalledWith([entries[0]]);
    } finally {
      textInput.remove();
      textarea.remove();
      select.remove();
      checkbox.remove();
    }
  });

  it('ignores all shortcuts when pane is inactive, a modal is open, or for unbound navigation keys', () => {
    const inactive = setupKeyboardHook({ isActivePane: false });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true }));
    expect(inactive.setSelectedIds).not.toHaveBeenCalled();
    inactive.unmount();

    const modalOpen = setupKeyboardHook({ anyModalOpen: true });
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
    expect(modalOpen.setSelectedIds).not.toHaveBeenCalled();
    modalOpen.unmount();

    // Unbound keys (ArrowDown, Enter, Backspace) are left alone
    const active = setupKeyboardHook();
    for (const key of ['ArrowDown', 'ArrowUp', 'Enter', 'Backspace']) {
      const ev = new KeyboardEvent('keydown', { key, cancelable: true });
      window.dispatchEvent(ev);
      expect(ev.defaultPrevented).toBe(false);
    }
    expect(active.setSelectedIds).not.toHaveBeenCalled();
    expect(active.setRenameTarget).not.toHaveBeenCalled();
    expect(active.handleDelete).not.toHaveBeenCalled();
    active.unmount();
  });

  it('ignores contentEditable targets, blocks Ctrl+A/F2/Delete while context menu is open, and clears renameError on F2', () => {
    const ready = setupKeyboardHook({ readOnly: false, selectedItems: [entries[0]] });

    const editable = document.createElement('div');
    editable.setAttribute('contenteditable', 'true');
    Object.defineProperty(editable, 'isContentEditable', { value: true, configurable: true });
    document.body.appendChild(editable);
    try {
      const ev = new KeyboardEvent('keydown', {
        key: 'a',
        ctrlKey: true,
        bubbles: true,
        cancelable: true,
      });
      editable.dispatchEvent(ev);
      expect(ev.defaultPrevented).toBe(false);
      expect(ready.setSelectedIds).not.toHaveBeenCalled();
    } finally {
      editable.remove();
    }

    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', cancelable: true }));
    expect(ready.setRenameError).toHaveBeenCalledWith('');
    ready.unmount();

    const withMenu = setupKeyboardHook({
      ctxMenu: { x: 10, y: 20, kind: 'item', targetEntry: entries[0] },
      selectedItems: [entries[0]],
    });
    window.dispatchEvent(
      new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, cancelable: true })
    );
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', cancelable: true }));
    window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', cancelable: true }));
    expect(withMenu.setSelectedIds).not.toHaveBeenCalled();
    expect(withMenu.setRenameTarget).not.toHaveBeenCalled();
    expect(withMenu.handleDelete).not.toHaveBeenCalled();
    withMenu.unmount();
  });
});
