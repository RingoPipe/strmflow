import { isDarkTheme, type ThemeId, type ThemePreference } from './presets';
import { resolveTheme } from './storage';

export interface DerivedThemeState {
  theme: ThemeId;
  dark: boolean;
  systemTheme: ThemeId;
}

export function deriveThemeState(pref: ThemePreference, systemDark: boolean): DerivedThemeState {
  const systemTheme: ThemeId = systemDark ? pref.darkTheme : pref.lightTheme;
  const theme = resolveTheme(pref, systemDark);
  const dark = isDarkTheme(theme);
  return { theme, dark, systemTheme };
}

export function buildFixedThemePreference(
  current: ThemePreference,
  nextTheme: ThemeId
): ThemePreference {
  return {
    mode: 'fixed',
    fixedTheme: nextTheme,
    lightTheme: isDarkTheme(nextTheme) ? current.lightTheme : nextTheme,
    darkTheme: isDarkTheme(nextTheme) ? nextTheme : current.darkTheme,
  };
}
