import type { DashboardWidgetInstance, DashboardWidgetSize } from '../../../types/dashboardLayout';
import {
  WIDGET_SIZE_SPECS,
  createWidgetInstance,
  normalizeWidgetSize,
  normalizeWidgetVariant,
} from './widgetRegistry';

export interface FluidPackOptions {
  gap?: number;
  maxPerRow?: number;
  singleColumnThreshold?: number;
}

export interface SimpleRect {
  top: number;
  bottom: number;
  left: number;
  width: number;
}

/**
 * Packs ordered widgets into fluid rows based on the canvas pixel width.
 * Every resulting row stretches to fill 100% width proportionally via each widget's size weight,
 * avoiding orphan gaps across arbitrary window sizes or card removals.
 */
export function packWidgetsIntoFluidRows<T extends { size: DashboardWidgetSize }>(
  items: readonly T[],
  containerWidth: number,
  options: FluidPackOptions = {}
): T[][] {
  const gap = options.gap ?? 16;
  const maxPerRow = options.maxPerRow ?? 3;
  const singleColumnThreshold = options.singleColumnThreshold ?? 580;
  const safeWidth = Number.isFinite(containerWidth) && containerWidth > 0 ? containerWidth : 1200;

  const rows: T[][] = [];
  let currentRow: T[] = [];
  let currentMinSum = 0;

  for (const item of items) {
    const spec = WIDGET_SIZE_SPECS[item.size] ?? WIDGET_SIZE_SPECS.M;

    if (safeWidth < singleColumnThreshold || spec.forceOwnRow) {
      if (currentRow.length > 0) {
        rows.push(currentRow);
        currentRow = [];
        currentMinSum = 0;
      }
      rows.push([item]);
      continue;
    }

    const needed = currentRow.length === 0 ? spec.minWidth : currentMinSum + gap + spec.minWidth;

    if (currentRow.length > 0 && (needed > safeWidth || currentRow.length >= maxPerRow)) {
      rows.push(currentRow);
      currentRow = [item];
      currentMinSum = spec.minWidth;
    } else {
      currentRow.push(item);
      currentMinSum = needed;
    }
  }

  if (currentRow.length > 0) {
    rows.push(currentRow);
  }

  return rows;
}

/**
 * Computes an oscillation-free insertion index from live pointer coordinates
 * against rendered non-ghost widget rects in layout order.
 */
export function computePointerInsertIndex(
  cardRects: readonly SimpleRect[],
  clientX: number,
  clientY: number,
  rowTolerancePx = 10
): number {
  if (cardRects.length === 0) return 0;

  for (let i = 0; i < cardRects.length; i += 1) {
    const rect = cardRects[i];
    if (clientY < rect.top - rowTolerancePx) {
      return i;
    }
    if (clientY <= rect.bottom + rowTolerancePx) {
      const midX = rect.left + rect.width * 0.5;
      if (clientX < midX) {
        return i;
      }
    }
  }

  return cardRects.length;
}

export function insertWidgetAt(
  list: readonly DashboardWidgetInstance[],
  widget: DashboardWidgetInstance,
  index: number
): DashboardWidgetInstance[] {
  if (list.some((existing) => existing.type === widget.type)) {
    return [...list];
  }
  const clamped = Math.max(0, Math.min(list.length, index));
  const next = [...list];
  next.splice(clamped, 0, widget);
  return next;
}

export function reorderWidgetByUid(
  list: readonly DashboardWidgetInstance[],
  uid: string,
  targetIndex: number
): DashboardWidgetInstance[] {
  const fromIndex = list.findIndex((item) => item.uid === uid);
  if (fromIndex < 0) return [...list];

  const remaining = list.filter((item) => item.uid !== uid);
  const clamped = Math.max(0, Math.min(remaining.length, targetIndex));
  remaining.splice(clamped, 0, list[fromIndex]);
  return remaining;
}

export function moveWidgetByStep(
  list: readonly DashboardWidgetInstance[],
  uid: string,
  delta: -1 | 1
): DashboardWidgetInstance[] {
  const fromIndex = list.findIndex((item) => item.uid === uid);
  if (fromIndex < 0) return [...list];
  const nextIndex = fromIndex + delta;
  if (nextIndex < 0 || nextIndex >= list.length) return [...list];
  const next = [...list];
  const [moved] = next.splice(fromIndex, 1);
  next.splice(nextIndex, 0, moved);
  return next;
}

export function removeWidgetByUid(
  list: readonly DashboardWidgetInstance[],
  uid: string
): DashboardWidgetInstance[] {
  return list.filter((item) => item.uid !== uid);
}

export function updateWidgetSize(
  list: readonly DashboardWidgetInstance[],
  uid: string,
  size: DashboardWidgetSize
): DashboardWidgetInstance[] {
  return list.map((item) =>
    item.uid === uid ? { ...item, size: normalizeWidgetSize(item.type, size, 'desktop') } : item
  );
}

export function updateWidgetVariant(
  list: readonly DashboardWidgetInstance[],
  uid: string,
  variant: string
): DashboardWidgetInstance[] {
  return list.map((item) =>
    item.uid === uid ? { ...item, variant: normalizeWidgetVariant(item.type, variant) } : item
  );
}

/**
 * Generates a streamlined mobile profile derived from the current desktop layout:
 * converts dual recent-added/recent-deleted into compact merged activity when both exist
 * and selects mobile-friendly variants.
 */
export function deriveMobileFromDesktop(
  desktopWidgets: readonly DashboardWidgetInstance[]
): DashboardWidgetInstance[] {
  const hasAdded = desktopWidgets.some((w) => w.type === 'recent-added');
  const hasDeleted = desktopWidgets.some((w) => w.type === 'recent-deleted');
  const mergePair = hasAdded && hasDeleted;
  const seen = new Set<string>();
  const result: DashboardWidgetInstance[] = [];

  for (const item of desktopWidgets) {
    if (mergePair && (item.type === 'recent-added' || item.type === 'recent-deleted')) {
      if (!seen.has('activity-merged')) {
        seen.add('activity-merged');
        result.push(createWidgetInstance('activity-merged', 'mobile', { variant: 'compact' }));
      }
      continue;
    }
    if (seen.has(item.type)) continue;
    seen.add(item.type);

    const mobileVariant =
      item.type === 'hero'
        ? 'strip'
        : item.type === 'attention'
          ? 'compact'
          : item.type === 'posters'
            ? 'compact'
            : item.variant;
    result.push(createWidgetInstance(item.type, 'mobile', { variant: mobileVariant }));
  }

  return result;
}
