import { useRef, useState } from 'react';
import type { ThemePreference } from './presets';
import { getSystemDarkPreference, readThemePreference } from './storage';
import { deriveThemeState } from './themeState';
import { useThemeActions } from './useThemeActions';
import { useThemeSync } from './useThemeSync';

export function useTheme() {
  const [pref, setPref] = useState<ThemePreference>(() => readThemePreference());
  const [systemDark, setSystemDark] = useState<boolean>(() => getSystemDarkPreference());

  const prefRef = useRef<ThemePreference>(pref);
  prefRef.current = pref;

  const systemDarkRef = useRef<boolean>(systemDark);
  systemDarkRef.current = systemDark;

  const { theme, dark, systemTheme } = deriveThemeState(pref, systemDark);

  useThemeSync({
    theme,
    mode: pref.mode,
    prefRef,
    systemDarkRef,
    setPref,
    setSystemDark,
  });

  const { setTheme, setMode, setLightTheme, setDarkTheme, setDark, toggleDark } = useThemeActions({
    prefRef,
    systemDarkRef,
    setPref,
    setSystemDark,
  });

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
