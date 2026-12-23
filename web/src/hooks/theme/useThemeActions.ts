import { type Dispatch, type MutableRefObject, type SetStateAction, useCallback } from 'react';
import { applyThemeToDocument, dispatchThemeSync, runWithViewTransition } from './dom';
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
  readRememberedDarkVariant,
  readRememberedLightVariant,
  resolveTheme,
  writeStoredSystemMode,
  writeStoredTheme,
  writeStoredVariant,
} from './storage';
import { buildFixedThemePreference } from './themeState';

export interface UseThemeActionsOptions {
  prefRef: MutableRefObject<ThemePreference>;
  systemDarkRef: MutableRefObject<boolean>;
  setPref: Dispatch<SetStateAction<ThemePreference>>;
  setSystemDark: Dispatch<SetStateAction<boolean>>;
}

export interface ThemeActions {
  setTheme: (nextTheme: ThemeId) => void;
  setMode: (nextMode: ThemeMode) => void;
  setLightTheme: (nextLight: LightThemeId) => void;
  setDarkTheme: (nextDark: DarkThemeId) => void;
  setDark: (value: SetStateAction<boolean>) => void;
  toggleDark: () => void;
}

export function useThemeActions({
  prefRef,
  systemDarkRef,
  setPref,
  setSystemDark,
}: UseThemeActionsOptions): ThemeActions {
  const commitFixedTheme = useCallback(
    (nextTheme: ThemeId) => {
      const nextPref = buildFixedThemePreference(prefRef.current, nextTheme);
      prefRef.current = nextPref;
      writeStoredTheme(nextTheme);
      const commit = () => {
        setPref(nextPref);
        applyThemeToDocument(nextTheme, 'fixed');
        dispatchThemeSync(nextPref, nextTheme);
      };
      runWithViewTransition(commit);
    },
    [prefRef, setPref]
  );

  const commitVariantPreference = useCallback(
    (nextPref: ThemePreference) => {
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
    },
    [prefRef, systemDarkRef, setPref]
  );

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
    [commitFixedTheme, prefRef, systemDarkRef, setPref, setSystemDark]
  );

  const setLightTheme = useCallback(
    (nextLight: LightThemeId) => {
      writeStoredVariant('light', nextLight);
      commitVariantPreference({
        ...prefRef.current,
        lightTheme: nextLight,
      });
    },
    [commitVariantPreference, prefRef]
  );

  const setDarkTheme = useCallback(
    (nextDark: DarkThemeId) => {
      writeStoredVariant('dark', nextDark);
      commitVariantPreference({
        ...prefRef.current,
        darkTheme: nextDark,
      });
    },
    [commitVariantPreference, prefRef]
  );

  const setDark = useCallback(
    (value: SetStateAction<boolean>) => {
      const currentTheme = resolveTheme(prefRef.current, systemDarkRef.current);
      const nextIsDark = typeof value === 'function' ? value(isDarkTheme(currentTheme)) : value;
      const nextTheme = nextIsDark
        ? readRememberedDarkVariant(prefRef.current.darkTheme)
        : readRememberedLightVariant(prefRef.current.lightTheme);
      commitFixedTheme(nextTheme);
    },
    [commitFixedTheme, prefRef, systemDarkRef]
  );

  const toggleDark = useCallback(() => {
    setDark((isCurrentlyDark) => !isCurrentlyDark);
  }, [setDark]);

  return {
    setTheme,
    setMode,
    setLightTheme,
    setDarkTheme,
    setDark,
    toggleDark,
  };
}
