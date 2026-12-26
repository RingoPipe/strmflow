import type {
  MediaCatalogStoreState,
  MediaMigrationStatusFilter,
  MediaMigrationSubTab,
  PosterWallDensity,
  StoredPrefs,
} from './types';

export const PREFS_STORAGE_KEY = 'strmflow.mediaMigration.prefs.v1';

const VALID_SUB_TABS: readonly MediaMigrationSubTab[] = ['wall', 'rules'];
const VALID_FILTERS: readonly MediaMigrationStatusFilter[] = [
  'all',
  'ready',
  'season_ended',
  'series_ended',
  'airing',
];
const VALID_DENSITIES: readonly PosterWallDensity[] = ['compact', 'comfortable'];

export function readStoredPrefs(): StoredPrefs {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return {};
    const raw = window.localStorage.getItem(PREFS_STORAGE_KEY);
    if (!raw) return {};
    const parsed: unknown = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return {};
    const record = parsed as Record<string, unknown>;
    const prefs: StoredPrefs = {};
    if (typeof record.srcTaskId === 'string') prefs.srcTaskId = record.srcTaskId;
    if (typeof record.dstTaskId === 'string') prefs.dstTaskId = record.dstTaskId;
    if (VALID_SUB_TABS.includes(record.subTab as MediaMigrationSubTab)) {
      prefs.subTab = record.subTab as MediaMigrationSubTab;
    }
    if (VALID_FILTERS.includes(record.filter as MediaMigrationStatusFilter)) {
      prefs.filter = record.filter as MediaMigrationStatusFilter;
    }
    if (VALID_DENSITIES.includes(record.density as PosterWallDensity)) {
      prefs.density = record.density as PosterWallDensity;
    }
    return prefs;
  } catch {
    return {};
  }
}

export function writeStoredPrefs(next: MediaCatalogStoreState): void {
  try {
    if (typeof window === 'undefined' || !window.localStorage) return;
    const payload: StoredPrefs = {
      srcTaskId: next.srcTaskId,
      dstTaskId: next.dstTaskId,
      subTab: next.subTab,
      filter: next.filter,
      density: next.density,
    };
    window.localStorage.setItem(PREFS_STORAGE_KEY, JSON.stringify(payload));
  } catch {
    // Ignore storage quota or private mode errors
  }
}

export function clearStoredPrefs(): void {
  try {
    if (typeof window !== 'undefined' && window.localStorage) {
      window.localStorage.removeItem(PREFS_STORAGE_KEY);
    }
  } catch {
    // Ignore storage cleanup errors
  }
}
