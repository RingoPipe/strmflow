import { describe, expect, it } from 'vitest';
import {
  buildGridRows,
  filterNodeCatalogGroups,
  findGridPosition,
  resolveNextMenuFocusTarget,
  shouldAlignPopoverLeft,
} from './navigationHelpers';

describe('add-node-popover navigationHelpers', () => {
  it('filters catalog groups by label, kind, and category label', () => {
    const allGroups = filterNodeCatalogGroups('');
    expect(allGroups.map((g) => g.category)).toEqual(['trigger', 'control', 'core', 'ext']);

    const byKind = filterNodeCatalogGroups('  HTTP_REQUEST ');
    expect(byKind).toHaveLength(1);
    expect(byKind[0].category).toBe('ext');
    expect(byKind[0].items.map((item) => item.kind)).toEqual(['http_request']);

    const byCategory = filterNodeCatalogGroups('触发器');
    expect(byCategory).toHaveLength(1);
    expect(byCategory[0].category).toBe('trigger');

    expect(filterNodeCatalogGroups('nonexistent_xyz')).toEqual([]);
  });

  it('builds 2-column grid rows across groups and finds grid positions', () => {
    const groups = filterNodeCatalogGroups('');
    const rows = buildGridRows(groups);

    expect(rows[0]).toEqual([0, 1]);
    expect(rows[1]).toEqual([2, 3]);
    expect(findGridPosition(rows, 0)).toEqual({ rowIdx: 0, colIdx: 0 });
    expect(findGridPosition(rows, 3)).toEqual({ rowIdx: 1, colIdx: 1 });
    expect(findGridPosition(rows, 999)).toBeNull();
  });

  it('resolves keyboard focus targets across search input, grid rows, and boundaries', () => {
    const gridRows = [[0, 1], [2], [3, 4]];
    const itemCount = 5;

    // Empty menu returns null for any key
    expect(
      resolveNextMenuFocusTarget('ArrowDown', {
        isSearchFocused: true,
        currentIdx: -1,
        itemCount: 0,
        gridRows: [],
      })
    ).toBeNull();

    // From search input, only ArrowDown moves to item 0
    expect(
      resolveNextMenuFocusTarget('ArrowDown', {
        isSearchFocused: true,
        currentIdx: -1,
        itemCount,
        gridRows,
      })
    ).toBe(0);
    expect(
      resolveNextMenuFocusTarget('ArrowUp', {
        isSearchFocused: true,
        currentIdx: -1,
        itemCount,
        gridRows,
      })
    ).toBeNull();
    expect(
      resolveNextMenuFocusTarget('ArrowRight', {
        isSearchFocused: true,
        currentIdx: -1,
        itemCount,
        gridRows,
      })
    ).toBeNull();

    // ArrowDown clamps column into shorter row and wraps at bottom
    expect(
      resolveNextMenuFocusTarget('ArrowDown', {
        isSearchFocused: false,
        currentIdx: 1,
        itemCount,
        gridRows,
      })
    ).toBe(2);
    expect(
      resolveNextMenuFocusTarget('ArrowDown', {
        isSearchFocused: false,
        currentIdx: 4,
        itemCount,
        gridRows,
      })
    ).toBe(1);
    expect(
      resolveNextMenuFocusTarget('ArrowDown', {
        isSearchFocused: false,
        currentIdx: 99,
        itemCount,
        gridRows,
      })
    ).toBe(0);

    // ArrowUp returns to search from row 0 or unknown index, and clamps on shorter rows
    expect(
      resolveNextMenuFocusTarget('ArrowUp', {
        isSearchFocused: false,
        currentIdx: 0,
        itemCount,
        gridRows,
      })
    ).toBe('search');
    expect(
      resolveNextMenuFocusTarget('ArrowUp', {
        isSearchFocused: false,
        currentIdx: -1,
        itemCount,
        gridRows,
      })
    ).toBe('search');
    expect(
      resolveNextMenuFocusTarget('ArrowUp', {
        isSearchFocused: false,
        currentIdx: 4,
        itemCount,
        gridRows,
      })
    ).toBe(2);

    // Horizontal, Home, End, and unhandled keys
    expect(
      resolveNextMenuFocusTarget('ArrowRight', {
        isSearchFocused: false,
        currentIdx: -1,
        itemCount,
        gridRows,
      })
    ).toBe(0);
    expect(
      resolveNextMenuFocusTarget('ArrowRight', {
        isSearchFocused: false,
        currentIdx: 4,
        itemCount,
        gridRows,
      })
    ).toBe(0);
    expect(
      resolveNextMenuFocusTarget('ArrowLeft', {
        isSearchFocused: false,
        currentIdx: 0,
        itemCount,
        gridRows,
      })
    ).toBe(4);
    expect(
      resolveNextMenuFocusTarget('ArrowLeft', {
        isSearchFocused: false,
        currentIdx: 2,
        itemCount,
        gridRows,
      })
    ).toBe(1);
    expect(
      resolveNextMenuFocusTarget('Home', {
        isSearchFocused: false,
        currentIdx: 3,
        itemCount,
        gridRows,
      })
    ).toBe(0);
    expect(
      resolveNextMenuFocusTarget('End', {
        isSearchFocused: false,
        currentIdx: 1,
        itemCount,
        gridRows,
      })
    ).toBe(4);
    expect(
      resolveNextMenuFocusTarget('Enter', {
        isSearchFocused: false,
        currentIdx: 1,
        itemCount,
        gridRows,
      })
    ).toBeNull();
  });

  it('determines left alignment when popover would overflow the left viewport edge', () => {
    expect(shouldAlignPopoverLeft({ right: 120 })).toBe(true);
    expect(shouldAlignPopoverLeft({ right: 327 })).toBe(true);
    expect(shouldAlignPopoverLeft({ right: 328 })).toBe(false);
    expect(shouldAlignPopoverLeft({ right: 640 })).toBe(false);
  });
});
