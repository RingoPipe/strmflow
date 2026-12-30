import type {
  DashboardDeviceProfile,
  DashboardLayoutConfig,
  DashboardWidgetInstance,
} from '../../../types/dashboardLayout';
import { getDefaultDashboardLayout } from './layoutPresets';
import { isWidgetType, normalizeWidgetSize, normalizeWidgetVariant } from './widgetRegistry';

export const DASHBOARD_LAYOUT_STORAGE_KEY = 'strmflow_dashboard_layout_v1';

function isPlainRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function sanitizeProfileList(
  rawList: unknown,
  profile: DashboardDeviceProfile,
  fallback: readonly DashboardWidgetInstance[]
): DashboardWidgetInstance[] {
  if (!Array.isArray(rawList)) {
    return fallback.map((item) => ({ ...item }));
  }

  const seenTypes = new Set<string>();
  const seenUids = new Set<string>();
  const cleaned: DashboardWidgetInstance[] = [];

  for (let i = 0; i < rawList.length; i += 1) {
    const entry = rawList[i];
    if (!isPlainRecord(entry) || !isWidgetType(entry.type)) {
      continue;
    }
    if (seenTypes.has(entry.type)) {
      continue;
    }
    seenTypes.add(entry.type);

    const rawUid = typeof entry.uid === 'string' && entry.uid.trim() ? entry.uid.trim() : '';
    const uid = rawUid && !seenUids.has(rawUid) ? rawUid : `${profile}-${entry.type}-${i + 1}`;
    seenUids.add(uid);

    cleaned.push({
      uid,
      type: entry.type,
      size: normalizeWidgetSize(entry.type, entry.size, profile),
      variant: normalizeWidgetVariant(entry.type, entry.variant),
    });
  }

  return cleaned;
}

export function sanitizeDashboardLayout(raw: unknown): DashboardLayoutConfig {
  const defaults = getDefaultDashboardLayout();
  if (!isPlainRecord(raw)) {
    return defaults;
  }

  return {
    version: 1,
    desktop: sanitizeProfileList(raw.desktop, 'desktop', defaults.desktop),
    mobile: sanitizeProfileList(raw.mobile, 'mobile', defaults.mobile),
  };
}

export function areWidgetListsEqual(
  a: readonly DashboardWidgetInstance[],
  b: readonly DashboardWidgetInstance[]
): boolean {
  if (a.length !== b.length) return false;
  for (let i = 0; i < a.length; i += 1) {
    if (a[i].type !== b[i].type || a[i].size !== b[i].size || a[i].variant !== b[i].variant) {
      return false;
    }
  }
  return true;
}

export function areDashboardLayoutsEqual(
  a: DashboardLayoutConfig,
  b: DashboardLayoutConfig
): boolean {
  return areWidgetListsEqual(a.desktop, b.desktop) && areWidgetListsEqual(a.mobile, b.mobile);
}

export function loadDashboardLayout(): DashboardLayoutConfig {
  if (typeof window === 'undefined' || typeof window.localStorage === 'undefined') {
    return getDefaultDashboardLayout();
  }
  try {
    const raw = window.localStorage.getItem(DASHBOARD_LAYOUT_STORAGE_KEY);
    if (!raw) return getDefaultDashboardLayout();
    const parsed: unknown = JSON.parse(raw);
    return sanitizeDashboardLayout(parsed);
  } catch {
    return getDefaultDashboardLayout();
  }
}

export function saveDashboardLayout(layout: DashboardLayoutConfig): boolean {
  if (typeof window === 'undefined' || typeof window.localStorage === 'undefined') {
    return false;
  }
  try {
    const normalized = sanitizeDashboardLayout(layout);
    window.localStorage.setItem(DASHBOARD_LAYOUT_STORAGE_KEY, JSON.stringify(normalized));
    return true;
  } catch {
    return false;
  }
}

export function clearDashboardLayoutStorage(): void {
  if (typeof window === 'undefined' || typeof window.localStorage === 'undefined') {
    return;
  }
  try {
    window.localStorage.removeItem(DASHBOARD_LAYOUT_STORAGE_KEY);
  } catch {
    // Ignore storage cleanup errors in restricted browser contexts.
  }
}

export function exportDashboardLayoutJson(layout: DashboardLayoutConfig): string {
  return JSON.stringify(sanitizeDashboardLayout(layout), null, 2);
}

export function parseDashboardLayoutJson(
  rawText: string
): { ok: true; layout: DashboardLayoutConfig } | { ok: false; error: string } {
  const trimmed = rawText.trim();
  if (!trimmed) {
    return { ok: false, error: '导入内容不能为空' };
  }
  let parsed: unknown;
  try {
    parsed = JSON.parse(trimmed);
  } catch {
    return { ok: false, error: 'JSON 格式无效，请检查语法后重试' };
  }
  if (!isPlainRecord(parsed) || (!Array.isArray(parsed.desktop) && !Array.isArray(parsed.mobile))) {
    return { ok: false, error: '缺少有效的 desktop 或 mobile 布局配置数组' };
  }
  return { ok: true, layout: sanitizeDashboardLayout(parsed) };
}
