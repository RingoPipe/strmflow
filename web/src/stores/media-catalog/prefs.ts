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
    const parsed = JSON.parse(raw) as Record<string, unknown>;
    const prefs: StoredPrefs = {};
    if (typeof parsed.srcTaskId === 'string') prefs.srcTaskId = parsed.srcTaskId;
    if (typeof parsed.dstTaskId === 'string') prefs.dstTaskId = parsed.dstTaskId;
    if (VALID_SUB_TABS.includes(parsed.subTab as MediaMigrationSubTab)) {
      prefs.subTab = parsed.subTab as MediaMigrationSubTab;
    }
    if (VALID_FILTERS.includes(parsed.filter as MediaMigrationStatusFilter)) {
      prefs.filter = parsed.filter as MediaMigrationStatusFilter;
    }
    if (VALID_DENSITIES.includes(parsed.density as PosterWallDensity)) {
      prefs.density = parsed.density as PosterWallDensity;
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
