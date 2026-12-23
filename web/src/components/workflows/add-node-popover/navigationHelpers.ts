import { WORKFLOW_NODE_CATALOG, type NodeMeta } from '../canvas/nodeCatalog';

export const NODE_POPOVER_CATEGORIES = ['trigger', 'control', 'core', 'ext'] as const;

export type NodePopoverCategory = (typeof NODE_POPOVER_CATEGORIES)[number];

export interface NodePopoverGroup {
  category: NodePopoverCategory;
  label: string;
  items: NodeMeta[];
}

export interface GridPosition {
  rowIdx: number;
  colIdx: number;
}

export type MenuFocusTarget = 'search' | number | null;

export interface MenuKeyNavigationParams {
  isSearchFocused: boolean;
  currentIdx: number;
  itemCount: number;
  gridRows: readonly number[][];
}

export function filterNodeCatalogGroups(
  query: string,
  catalog: readonly NodeMeta[] = WORKFLOW_NODE_CATALOG
): NodePopoverGroup[] {
  const normalized = query.trim().toLowerCase();
  return NODE_POPOVER_CATEGORIES.map((category) => {
    const items = catalog.filter(
      (meta) =>
        meta.category === category &&
        (!normalized ||
          meta.label.toLowerCase().includes(normalized) ||
          meta.kind.toLowerCase().includes(normalized) ||
          meta.categoryLabel.toLowerCase().includes(normalized))
    );
    return {
      category,
      label: items[0]?.categoryLabel || '',
      items,
    };
  }).filter((group) => group.items.length > 0);
}

export function buildGridRows(groups: readonly NodePopoverGroup[]): number[][] {
  const rows: number[][] = [];
  let offset = 0;
  for (const group of groups) {
    for (let i = 0; i < group.items.length; i += 2) {
      const row = [offset + i];
      if (i + 1 < group.items.length) {
        row.push(offset + i + 1);
      }
      rows.push(row);
    }
    offset += group.items.length;
  }
  return rows;
}

export function findGridPosition(
  gridRows: readonly number[][],
  flatIdx: number
): GridPosition | null {
  for (let r = 0; r < gridRows.length; r++) {
    const c = gridRows[r].indexOf(flatIdx);
    if (c !== -1) return { rowIdx: r, colIdx: c };
  }
  return null;
}

export function resolveNextMenuFocusTarget(
  key: string,
  { isSearchFocused, currentIdx, itemCount, gridRows }: MenuKeyNavigationParams
): MenuFocusTarget {
  if (itemCount === 0) return null;

  if (key === 'ArrowDown') {
    if (isSearchFocused || currentIdx < 0) return 0;
    const pos = findGridPosition(gridRows, currentIdx);
    if (!pos) return 0;
    const nextRow = gridRows[(pos.rowIdx + 1) % gridRows.length];
    return nextRow[Math.min(pos.colIdx, nextRow.length - 1)];
  }

  if (isSearchFocused) return null;

  if (key === 'ArrowUp') {
    const pos = findGridPosition(gridRows, currentIdx);
    if (!pos || pos.rowIdx === 0) return 'search';
    const prevRow = gridRows[pos.rowIdx - 1];
    return prevRow[Math.min(pos.colIdx, prevRow.length - 1)];
  }

  if (key === 'ArrowRight') {
    return currentIdx < 0 ? 0 : (currentIdx + 1) % itemCount;
  }

  if (key === 'ArrowLeft') {
    return currentIdx <= 0 ? itemCount - 1 : currentIdx - 1;
  }

  if (key === 'Home') {
    return 0;
  }

  if (key === 'End') {
    return itemCount - 1;
  }

  return null;
}

export function shouldAlignPopoverLeft(
  triggerRect: Pick<DOMRect, 'right'>,
  menuWidth = 320,
  minMargin = 8
): boolean {
  return triggerRect.right - menuWidth < minMargin;
}
