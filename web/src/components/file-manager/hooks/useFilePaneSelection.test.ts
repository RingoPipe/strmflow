import type React from 'react';
import { act, renderHook } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';
import type { FmEntry } from '../../../types/filemanager';
import { makeFmEntry } from '../../../test/fixtures';
import { useFilePaneSelection } from './useFilePaneSelection';

const entries: FmEntry[] = [
  makeFmEntry({ id: 'e1', name: 'Alpha.mkv', path: '/data/strm/Alpha.mkv' }),
  makeFmEntry({ id: 'e2', name: 'Beta.mkv', path: '/data/strm/Beta.mkv' }),
  makeFmEntry({ id: 'e3', name: 'Gamma.mkv', path: '/data/strm/Gamma.mkv' }),
  makeFmEntry({ id: 'e4', name: 'Delta.mkv', path: '/data/strm/Delta.mkv' }),
];

const plainMod = { ctrlKey: false, metaKey: false, shiftKey: false };

function renderSelectionHook(initialEntries: FmEntry[] = entries) {
  const onActivatePane = vi.fn();
  const displayedEntriesRef = { current: initialEntries };
  const hook = renderHook(
    ({ list }) => {
      displayedEntriesRef.current = list;
      return useFilePaneSelection({
        displayedEntries: list,
        displayedEntriesRef,
        onActivatePane,
      });
    },
    { initialProps: { list: initialEntries } }
  );
  return { ...hook, onActivatePane, displayedEntriesRef };
}

describe('useFilePaneSelection', () => {
  it('handles single click selection and updates anchor index', () => {
    const { result, onActivatePane } = renderSelectionHook();

    act(() => {
      result.current.handleRowSelect(1, entries[1], plainMod);
    });

    expect(onActivatePane).toHaveBeenCalledTimes(1);
    expect(Array.from(result.current.selectedIds)).toEqual(['e2']);
    expect(result.current.anchorIdxRef.current).toBe(1);

    // Clicking another row replaces selection and updates anchor
    act(() => {
      result.current.handleRowSelect(3, entries[3], plainMod);
    });

    expect(Array.from(result.current.selectedIds)).toEqual(['e4']);
    expect(result.current.anchorIdxRef.current).toBe(3);
  });

  it('toggles multi-selection with Ctrl, Meta, and checkbox clicks', () => {
    const { result } = renderSelectionHook();

    // Ctrl+click adds items and updates anchor
    act(() => {
      result.current.handleRowSelect(0, entries[0], { ...plainMod, ctrlKey: true });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1']);
    expect(result.current.anchorIdxRef.current).toBe(0);

    // Meta+click adds another item
    act(() => {
      result.current.handleRowSelect(2, entries[2], { ...plainMod, metaKey: true });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1', 'e3']);
    expect(result.current.anchorIdxRef.current).toBe(2);

    // Checkbox click toggles an item on and off
    act(() => {
      result.current.handleRowSelect(3, entries[3], plainMod, true);
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1', 'e3', 'e4']);

    act(() => {
      result.current.handleRowSelect(0, entries[0], { ...plainMod, ctrlKey: true });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e3', 'e4']);
  });

  it('supports Shift range selection forward, backward, and additive with Ctrl/checkbox', () => {
    const { result } = renderSelectionHook();

    // Shift without anchor falls back to single select
    act(() => {
      result.current.handleRowSelect(1, entries[1], { ...plainMod, shiftKey: true });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e2']);
    expect(result.current.anchorIdxRef.current).toBe(1);

    // Forward Shift range (1..3) replaces selection
    act(() => {
      result.current.handleRowSelect(3, entries[3], { ...plainMod, shiftKey: true });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e2', 'e3', 'e4']);

    // Backward Shift range (1..0) replaces selection
    act(() => {
      result.current.handleRowSelect(0, entries[0], { ...plainMod, shiftKey: true });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1', 'e2']);

    // Shift+Ctrl range (1..3) adds onto existing selection
    act(() => {
      result.current.handleRowSelect(3, entries[3], {
        ctrlKey: true,
        metaKey: false,
        shiftKey: true,
      });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1', 'e2', 'e3', 'e4']);
  });

  it('toggles select-all and clear selection, including empty list handling', () => {
    const { result, rerender } = renderSelectionHook();

    act(() => {
      result.current.toggleSelectAll();
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1', 'e2', 'e3', 'e4']);
    expect(result.current.anchorIdxRef.current).toBe(0);

    // Calling toggleSelectAll again clears selection and anchor
    act(() => {
      result.current.toggleSelectAll();
    });
    expect(result.current.selectedIds.size).toBe(0);
    expect(result.current.anchorIdxRef.current).toBeNull();

    // Empty list keeps selection empty and anchor null
    rerender({ list: [] });
    act(() => {
      result.current.toggleSelectAll();
    });
    expect(result.current.selectedIds.size).toBe(0);
    expect(result.current.anchorIdxRef.current).toBeNull();
  });

  it('opens row and blank context menus with viewport clamping, preserves multi-selection, restores focus, and dismisses on scroll', () => {
    const { result, onActivatePane } = renderSelectionHook();
    const triggerBtn = document.createElement('button');
    document.body.appendChild(triggerBtn);

    try {
      // Pre-select e1 and e2
      act(() => {
        result.current.handleRowSelect(0, entries[0], plainMod);
        result.current.handleRowSelect(1, entries[1], { ...plainMod, ctrlKey: true });
      });

      const preventDefault = vi.fn();
      const stopPropagation = vi.fn();

      // Right-clicking an already-selected entry preserves multi-selection
      act(() => {
        result.current.openRowContextMenu(
          {
            preventDefault,
            stopPropagation,
            clientX: 9999,
            clientY: 9999,
            currentTarget: triggerBtn,
          } as unknown as React.MouseEvent,
          1,
          entries[1]
        );
      });

      expect(preventDefault).toHaveBeenCalledTimes(1);
      expect(stopPropagation).toHaveBeenCalledTimes(1);
      expect(Array.from(result.current.selectedIds)).toEqual(['e1', 'e2']);
      expect(result.current.ctxMenu).toEqual({
        x: Math.max(8, window.innerWidth - 216 - 8),
        y: Math.max(8, window.innerHeight - 340 - 8),
        kind: 'item',
        targetEntry: entries[1],
      });

      // Closing with restoreFocus=true focuses the connected trigger
      act(() => {
        result.current.closeContextMenu(true);
      });
      expect(result.current.ctxMenu).toBeNull();
      expect(triggerBtn).toHaveFocus();

      // Right-clicking an unselected entry replaces selection
      act(() => {
        result.current.openRowContextMenu(
          {
            preventDefault: vi.fn(),
            stopPropagation: vi.fn(),
            clientX: 40,
            clientY: 60,
            currentTarget: triggerBtn,
          } as unknown as React.MouseEvent,
          3,
          entries[3]
        );
      });
      expect(Array.from(result.current.selectedIds)).toEqual(['e4']);
      expect(result.current.anchorIdxRef.current).toBe(3);

      // Window scroll dismisses open context menu without restoring focus
      triggerBtn.blur();
      act(() => {
        window.dispatchEvent(new Event('scroll'));
      });
      expect(result.current.ctxMenu).toBeNull();
      expect(triggerBtn).not.toHaveFocus();

      // Open blank context menu via mouse event
      act(() => {
        result.current.openBlankContextMenu({
          preventDefault: vi.fn(),
          clientX: 50,
          clientY: 70,
          currentTarget: triggerBtn,
        } as unknown as React.MouseEvent);
      });
      expect(result.current.ctxMenu).toEqual({ x: 50, y: 70, kind: 'blank' });

      // Open from element anchors (row & blank)
      vi.spyOn(triggerBtn, 'getBoundingClientRect').mockReturnValue({
        left: 100,
        top: 120,
        right: 320,
        bottom: 150,
        width: 220,
        height: 30,
        x: 100,
        y: 120,
        toJSON: () => ({}),
      });

      act(() => {
        result.current.openRowContextMenuFromElement(triggerBtn, 0, entries[0]);
      });
      expect(result.current.ctxMenu?.kind).toBe('item');
      expect(result.current.ctxMenu?.targetEntry).toEqual(entries[0]);
      expect(Array.from(result.current.selectedIds)).toEqual(['e1']);

      act(() => {
        result.current.openBlankContextMenuFromElement(triggerBtn);
      });
      expect(result.current.ctxMenu?.kind).toBe('blank');
      expect(onActivatePane).toHaveBeenCalled();
    } finally {
      triggerBtn.remove();
    }
  });

  it('selects all displayed entries when selectedIds contains stale ids and clamps out-of-bounds shift anchor', () => {
    const { result } = renderSelectionHook();

    // Stale selectedIds with same cardinality as displayedEntries should still select all visible entries
    act(() => {
      result.current.setSelectedIds(new Set(['stale-1', 'stale-2', 'stale-3', 'stale-4']));
    });
    act(() => {
      result.current.toggleSelectAll();
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e1', 'e2', 'e3', 'e4']);

    // Out-of-bounds anchorIdxRef is clamped safely during Shift-click range selection
    act(() => {
      result.current.setSelectedIds(new Set());
      result.current.anchorIdxRef.current = 99;
    });
    act(() => {
      result.current.handleRowSelect(1, entries[1], { ...plainMod, shiftKey: true });
    });
    expect(Array.from(result.current.selectedIds)).toEqual(['e2', 'e3', 'e4']);
  });
});
