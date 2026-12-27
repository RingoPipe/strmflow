import { beforeEach, describe, expect, it } from 'vitest';
import type { DashboardWidgetInstance } from '../../../types/dashboardLayout';
import {
  computePointerInsertIndex,
  deriveMobileFromDesktop,
  insertWidgetAt,
  moveWidgetByStep,
  packWidgetsIntoFluidRows,
  removeWidgetByUid,
  reorderWidgetByUid,
  updateWidgetSize,
  updateWidgetVariant,
} from './layoutPacker';
import {
  DASHBOARD_PRESET_LIST,
  getDefaultDashboardLayout,
  getPresetWidgetsForProfile,
} from './layoutPresets';
import {
  areDashboardLayoutsEqual,
  areWidgetListsEqual,
  DASHBOARD_LAYOUT_STORAGE_KEY,
  exportDashboardLayoutJson,
  loadDashboardLayout,
  parseDashboardLayoutJson,
  sanitizeDashboardLayout,
  saveDashboardLayout,
} from './layoutStorage';
import {
  ALL_WIDGET_TYPES,
  createWidgetInstance,
  getWidgetMeta,
  isWidgetSize,
  isWidgetType,
  normalizeWidgetSize,
  normalizeWidgetVariant,
} from './widgetRegistry';

describe('widgetRegistry & layoutPresets', () => {
  it('validates widget types, sizes, variants, and creates normalized instances', () => {
    expect(ALL_WIDGET_TYPES.length).toBe(12);
    expect(isWidgetType('hero')).toBe(true);
    expect(isWidgetType('unknown-card')).toBe(false);
    expect(isWidgetSize('S')).toBe(true);
    expect(isWidgetSize('XL')).toBe(false);

    expect(normalizeWidgetSize('hero', 'S', 'desktop')).toBe('L');
    expect(normalizeWidgetSize('hero', 'full', 'desktop')).toBe('full');
    expect(normalizeWidgetSize('hero', 'L', 'mobile')).toBe('full');

    expect(normalizeWidgetVariant('hero', 'strip')).toBe('strip');
    expect(normalizeWidgetVariant('hero', 'nonexistent')).toBe('aura');

    const inst = createWidgetInstance('drive-channels', 'desktop', {
      size: 'M',
      variant: 'chips',
    });
    expect(inst.type).toBe('drive-channels');
    expect(inst.size).toBe('M');
    expect(inst.variant).toBe('chips');
    expect(getWidgetMeta('drive-channels').group).toBe('ops');
  });

  it('provides cloned presets for desktop and mobile profiles', () => {
    expect(DASHBOARD_PRESET_LIST.length).toBe(3);
    const desktopClassic = getPresetWidgetsForProfile('classic', 'desktop');
    const desktopClassicAgain = getPresetWidgetsForProfile('classic', 'desktop');
    expect(desktopClassic).not.toBe(desktopClassicAgain);
    expect(desktopClassic.map((w) => w.type)).toEqual([
      'hero',
      'attention',
      'posters',
      'recent-added',
      'recent-deleted',
    ]);
    const mobileOps = getPresetWidgetsForProfile('compact-ops', 'mobile');
    expect(mobileOps.every((w) => w.size === 'full')).toBe(true);
  });
});

describe('layoutPacker', () => {
  it('packs widgets fluidly according to canvas width and isolates full-width widgets', () => {
    const sample: DashboardWidgetInstance[] = [
      { uid: 'a', type: 'hero', size: 'L', variant: 'aura' },
      { uid: 'b', type: 'attention', size: 'S', variant: 'standard' },
      { uid: 'c', type: 'posters', size: 'full', variant: 'strip' },
      { uid: 'd', type: 'recent-added', size: 'M', variant: 'detailed' },
      { uid: 'e', type: 'recent-deleted', size: 'M', variant: 'detailed' },
    ];

    const wideRows = packWidgetsIntoFluidRows(sample, 1100);
    expect(wideRows.map((r) => r.map((x) => x.uid))).toEqual([['a', 'b'], ['c'], ['d', 'e']]);

    const mediumRows = packWidgetsIntoFluidRows(sample, 700);
    expect(mediumRows.map((r) => r.map((x) => x.uid))).toEqual([['a'], ['b'], ['c'], ['d'], ['e']]);

    const narrowRows = packWidgetsIntoFluidRows(sample, 420);
    expect(narrowRows.length).toBe(5);
    expect(narrowRows.every((r) => r.length === 1)).toBe(true);
  });

  it('enforces maxPerRow cap and handles invalid container widths', () => {
    const fourSmall = [
      { uid: '1', size: 'S' as const },
      { uid: '2', size: 'S' as const },
      { uid: '3', size: 'S' as const },
      { uid: '4', size: 'S' as const },
    ];
    const rows = packWidgetsIntoFluidRows(fourSmall, Number.NaN, { maxPerRow: 3 });
    expect(rows.map((r) => r.length)).toEqual([3, 1]);
  });

  it('computes oscillation-free pointer insertion indices across rows', () => {
    expect(computePointerInsertIndex([], 100, 100)).toBe(0);

    const rects = [
      { top: 0, bottom: 100, left: 0, width: 300 },
      { top: 0, bottom: 100, left: 320, width: 300 },
      { top: 120, bottom: 220, left: 0, width: 620 },
    ];
    expect(computePointerInsertIndex(rects, 50, -30)).toBe(0);
    expect(computePointerInsertIndex(rects, 100, 50)).toBe(0);
    expect(computePointerInsertIndex(rects, 260, 50)).toBe(1);
    expect(computePointerInsertIndex(rects, 560, 50)).toBe(2);
    expect(computePointerInsertIndex(rects, 400, 180)).toBe(3);
  });

  it('supports insert, reorder, step move, remove, size/variant update, and mobile derivation', () => {
    const base = getPresetWidgetsForProfile('classic', 'desktop');
    const added = insertWidgetAt(base, createWidgetInstance('active-jobs', 'desktop'), 1);
    expect(added[1].type).toBe('active-jobs');
    expect(insertWidgetAt(added, createWidgetInstance('active-jobs', 'desktop'), 0).length).toBe(
      added.length
    );

    const reordered = reorderWidgetByUid(added, added[1].uid, 0);
    expect(reordered[0].type).toBe('active-jobs');
    expect(reorderWidgetByUid(added, 'missing', 0).length).toBe(added.length);

    const movedRight = moveWidgetByStep(reordered, reordered[0].uid, 1);
    expect(movedRight[1].type).toBe('active-jobs');
    expect(moveWidgetByStep(reordered, reordered[0].uid, -1)[0].type).toBe('active-jobs');
    expect(moveWidgetByStep(reordered, 'missing', 1).length).toBe(reordered.length);

    const resized = updateWidgetSize(base, base[0].uid, 'full');
    expect(resized[0].size).toBe('full');
    const restyled = updateWidgetVariant(base, base[0].uid, 'strip');
    expect(restyled[0].variant).toBe('strip');

    const removed = removeWidgetByUid(base, base[1].uid);
    expect(removed.some((w) => w.type === 'attention')).toBe(false);

    const mobile = deriveMobileFromDesktop(base);
    expect(mobile.every((w) => w.size === 'full')).toBe(true);
    expect(mobile.some((w) => w.type === 'activity-merged')).toBe(true);
    expect(mobile.some((w) => w.type === 'recent-added')).toBe(false);
    expect(mobile.find((w) => w.type === 'hero')?.variant).toBe('strip');
  });
});

describe('layoutStorage', () => {
  beforeEach(() => {
    window.localStorage.clear();
  });

  it('loads defaults when storage is empty or corrupted and persists sanitized configs', () => {
    const initial = loadDashboardLayout();
    expect(areDashboardLayoutsEqual(initial, getDefaultDashboardLayout())).toBe(true);

    window.localStorage.setItem(DASHBOARD_LAYOUT_STORAGE_KEY, '{bad json');
    expect(areDashboardLayoutsEqual(loadDashboardLayout(), getDefaultDashboardLayout())).toBe(true);

    const custom = {
      version: 1 as const,
      desktop: getPresetWidgetsForProfile('minimal-monitor', 'desktop'),
      mobile: getPresetWidgetsForProfile('compact-ops', 'mobile'),
    };
    expect(saveDashboardLayout(custom)).toBe(true);
    const loaded = loadDashboardLayout();
    expect(areDashboardLayoutsEqual(loaded, custom)).toBe(true);
    expect(areWidgetListsEqual(loaded.desktop, initial.desktop)).toBe(false);
  });

  it('sanitizes duplicates and unknown entries and validates JSON import/export', () => {
    const sanitized = sanitizeDashboardLayout({
      desktop: [
        { uid: 'u1', type: 'hero', size: 'S', variant: 'bad' },
        { uid: 'u1', type: 'hero', size: 'full', variant: 'strip' },
        { uid: 'u2', type: 'unknown', size: 'M', variant: 'x' },
      ],
      mobile: 'not-an-array',
    });
    expect(sanitized.desktop).toHaveLength(1);
    expect(sanitized.desktop[0].size).toBe('L');
    expect(sanitized.desktop[0].variant).toBe('aura');
    expect(sanitized.mobile.length).toBeGreaterThan(0);

    expect(parseDashboardLayoutJson('   ').ok).toBe(false);
    expect(parseDashboardLayoutJson('{oops').ok).toBe(false);
    expect(parseDashboardLayoutJson('{"version":1}').ok).toBe(false);

    const exported = exportDashboardLayoutJson(sanitized);
    const parsed = parseDashboardLayoutJson(exported);
    expect(parsed.ok).toBe(true);
    if (parsed.ok) {
      expect(areDashboardLayoutsEqual(parsed.layout, sanitized)).toBe(true);
    }
  });
});
