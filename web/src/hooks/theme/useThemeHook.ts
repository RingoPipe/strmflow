import { type SetStateAction, useCallback, useEffect, useRef, useState } from 'react';
import {
  THEME_SYNC_EVENT,
  applyThemeToDocument,
  dispatchThemeSync,
  getActiveSyncPreference,
  runWithViewTransition,
} from './dom';
import {
  isDarkTheme,
  type DarkThemeId,
  type LightThemeId,
  type ThemeId,
  type ThemeMode,
  type ThemePreference,
} from './presets';
import {
  getSystemDarkPreference,
  isThemeStorageKey,
  parseStoredTheme,
  readRememberedDarkVariant,
  readRememberedLightVariant,
  readStoredTheme,
  readThemePreference,
  resolveTheme,
  subscribeSystemDarkPreference,
  writeStoredSystemMode,
  writeStoredTheme,
  writeStoredVariant,
} from './storage';

export function useTheme() {
  const [pref, setPref] = useState<ThemePreference>(() => readThemePreference());
  const [systemDark, setSystemDark] = useState<boolean>(() => getSystemDarkPreference());

  const prefRef = useRef<ThemePreference>(pref);
  prefRef.current = pref;

  const systemDarkRef = useRef<boolean>(systemDark);
  systemDarkRef.current = systemDark;

  const systemTheme: ThemeId = systemDark ? pref.darkTheme : pref.lightTheme;
  const theme = resolveTheme(pref, systemDark);
  const dark = isDarkTheme(theme);

  useEffect(() => {
    applyThemeToDocument(theme, pref.mode);
  }, [theme, pref.mode]);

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
      const updated: ThemePreference = {
        mode: 'fixed',
        fixedTheme: next,
        lightTheme: isDarkTheme(next) ? prefRef.current.lightTheme : next,
        darkTheme: isDarkTheme(next) ? next : prefRef.current.darkTheme,
      };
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
  }, []);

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
  }, []);

  const commitFixedTheme = useCallback((nextTheme: ThemeId) => {
    const nextPref: ThemePreference = {
      mode: 'fixed',
      fixedTheme: nextTheme,
      lightTheme: isDarkTheme(nextTheme) ? prefRef.current.lightTheme : nextTheme,
      darkTheme: isDarkTheme(nextTheme) ? nextTheme : prefRef.current.darkTheme,
    };
    prefRef.current = nextPref;
    writeStoredTheme(nextTheme);
    const commit = () => {
      setPref(nextPref);
      applyThemeToDocument(nextTheme, 'fixed');
      dispatchThemeSync(nextPref, nextTheme);
    };
    runWithViewTransition(commit);
  }, []);

  const setTheme = useCallback(
    (nextTheme: ThemeId) => {
      commitFixedTheme(nextTheme);
    },
    [commitFixedTheme]
  );

  const setMode = useCallback(
    (nextMode: ThemeMode) => {
      if (nextMode === 'fixed') {
        const currentTheme = resolveTheme(prefRef.current, systemDarkRef.current);
        commitFixedTheme(currentTheme);
        return;
      }
      const prevFixedTheme = prefRef.current.fixedTheme;
      const latestSystemDark = getSystemDarkPreference();
      systemDarkRef.current = latestSystemDark;
      const nextPref: ThemePreference = {
        ...prefRef.current,
        mode: 'system',
        fixedTheme: null,
      };
      prefRef.current = nextPref;
      if (prevFixedTheme !== null) {
        if (isDarkTheme(prevFixedTheme)) {
          writeStoredVariant('dark', nextPref.darkTheme);
        } else {
          writeStoredVariant('light', nextPref.lightTheme);
        }
      }
      writeStoredSystemMode();
      const resolved = resolveTheme(nextPref, latestSystemDark);
      const commit = () => {
        setSystemDark(latestSystemDark);
        setPref(nextPref);
        applyThemeToDocument(resolved, 'system');
        dispatchThemeSync(nextPref, resolved);
      };
      runWithViewTransition(commit);
    },
    [commitFixedTheme]
  );

  const setLightTheme = useCallback((nextLight: LightThemeId) => {
    writeStoredVariant('light', nextLight);
    const nextPref: ThemePreference = {
      ...prefRef.current,
      lightTheme: nextLight,
    };
    const prevResolved = resolveTheme(prefRef.current, systemDarkRef.current);
    const nextResolved = resolveTheme(nextPref, systemDarkRef.current);
    prefRef.current = nextPref;
    const commit = () => {
      setPref(nextPref);
      applyThemeToDocument(nextResolved, nextPref.mode);
      dispatchThemeSync(nextPref, nextResolved);
    };
    if (prevResolved !== nextResolved) {
      runWithViewTransition(commit);
    } else {
      commit();
    }
  }, []);

  const setDarkTheme = useCallback((nextDark: DarkThemeId) => {
    writeStoredVariant('dark', nextDark);
    const nextPref: ThemePreference = {
      ...prefRef.current,
      darkTheme: nextDark,
    };
    const prevResolved = resolveTheme(prefRef.current, systemDarkRef.current);
    const nextResolved = resolveTheme(nextPref, systemDarkRef.current);
    prefRef.current = nextPref;
    const commit = () => {
      setPref(nextPref);
      applyThemeToDocument(nextResolved, nextPref.mode);
      dispatchThemeSync(nextPref, nextResolved);
    };
    if (prevResolved !== nextResolved) {
      runWithViewTransition(commit);
    } else {
      commit();
    }
  }, []);

  const setDark = useCallback(
    (value: SetStateAction<boolean>) => {
      const currentTheme = resolveTheme(prefRef.current, systemDarkRef.current);
      const nextIsDark = typeof value === 'function' ? value(isDarkTheme(currentTheme)) : value;
      const nextTheme = nextIsDark
        ? readRememberedDarkVariant(prefRef.current.darkTheme)
        : readRememberedLightVariant(prefRef.current.lightTheme);
      commitFixedTheme(nextTheme);
    },
    [commitFixedTheme]
  );

  const toggleDark = useCallback(() => {
    setDark((isCurrentlyDark) => !isCurrentlyDark);
  }, [setDark]);

  return {
    dark,
    theme,
    mode: pref.mode,
    systemDark,
    systemTheme,
    lightTheme: pref.lightTheme,
    darkTheme: pref.darkTheme,
    setTheme,
    setMode,
    setLightTheme,
    setDarkTheme,
    setDark,
    toggleDark,
  };
}
