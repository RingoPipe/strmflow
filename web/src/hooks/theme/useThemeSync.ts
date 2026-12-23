import { type Dispatch, type MutableRefObject, type SetStateAction, useEffect } from 'react';
import { THEME_SYNC_EVENT, applyThemeToDocument, getActiveSyncPreference } from './dom';
import type { ThemeId, ThemeMode, ThemePreference } from './presets';
import {
  isThemeStorageKey,
  parseStoredTheme,
  readStoredTheme,
  readThemePreference,
  subscribeSystemDarkPreference,
} from './storage';
import { buildFixedThemePreference } from './themeState';

export interface UseThemeSyncOptions {
  theme: ThemeId;
  mode: ThemeMode;
  prefRef: MutableRefObject<ThemePreference>;
  systemDarkRef: MutableRefObject<boolean>;
  setPref: Dispatch<SetStateAction<ThemePreference>>;
  setSystemDark: Dispatch<SetStateAction<boolean>>;
}

export function useThemeSync({
  theme,
  mode,
  prefRef,
  systemDarkRef,
  setPref,
  setSystemDark,
}: UseThemeSyncOptions): void {
  useEffect(() => {
    applyThemeToDocument(theme, mode);
  }, [theme, mode]);

  useEffect(() => {
    if (typeof window === 'undefined') {
      return;
    }
    const handleSync = (event: Event) => {
      const syncedPref = getActiveSyncPreference();
      if (syncedPref) {
        prefRef.current = syncedPref;
        setPref(syncedPref);
        return;
      }
      const next = parseStoredTheme((event as CustomEvent<ThemeId>).detail ?? null);
      if (!next) return;
      const updated = buildFixedThemePreference(prefRef.current, next);
      prefRef.current = updated;
      setPref(updated);
    };
    const handleStorage = (event: StorageEvent) => {
      if (!isThemeStorageKey(event.key)) {
        return;
      }
      const nextPref = readThemePreference();
      prefRef.current = nextPref;
      setPref(nextPref);
    };
    window.addEventListener(THEME_SYNC_EVENT, handleSync);
    window.addEventListener('storage', handleStorage);
    return () => {
      window.removeEventListener(THEME_SYNC_EVENT, handleSync);
      window.removeEventListener('storage', handleStorage);
    };
  }, [prefRef, setPref]);

  useEffect(() => {
    return subscribeSystemDarkPreference((nextSystemDark) => {
      systemDarkRef.current = nextSystemDark;
      setSystemDark(nextSystemDark);
      if (prefRef.current.mode !== 'system') {
        return;
      }
      const externalFixed = readStoredTheme();
      if (externalFixed !== null) {
        const nextPref: ThemePreference = {
          ...prefRef.current,
          mode: 'fixed',
          fixedTheme: externalFixed,
        };
        prefRef.current = nextPref;
        setPref(nextPref);
      }
    });
  }, [prefRef, systemDarkRef, setPref, setSystemDark]);
}
