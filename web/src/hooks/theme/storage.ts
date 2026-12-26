import {
  isDarkTheme,
  type DarkThemeId,
  type LightThemeId,
  type ThemeId,
  type ThemePreference,
} from './presets';

export const THEME_STORAGE_KEY = 'strmflow_theme';
export const LAST_LIGHT_KEY = 'strmflow_theme_last_light';
export const LAST_DARK_KEY = 'strmflow_theme_last_dark';
export const SYSTEM_MODE_VALUE = 'system';
export const DARK_MEDIA_QUERY = '(prefers-color-scheme: dark)';
export const REDUCED_MOTION_MEDIA_QUERY = '(prefers-reduced-motion: reduce)';

export function matchesMediaQuery(query: string): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  try {
    return Boolean(window.matchMedia(query)?.matches);
  } catch {
    return false;
  }
}

export function getSystemDarkPreference(): boolean {
  return matchesMediaQuery(DARK_MEDIA_QUERY);
}

export function isThemeStorageKey(key: string | null): boolean {
  return (
    key === null || key === THEME_STORAGE_KEY || key === LAST_LIGHT_KEY || key === LAST_DARK_KEY
  );
}

function parseLightTheme(raw: string | null): LightThemeId | null {
  if (raw === 'fog-light' || raw === 'mist-light') {
    return raw;
  }
  return null;
}

function parseDarkTheme(raw: string | null): DarkThemeId | null {
  if (raw === 'carbon-dark' || raw === 'soft-graphite') {
    return raw;
  }
  return null;
}

export function parseStoredTheme(raw: string | null): ThemeId | null {
  if (
    raw === 'fog-light' ||
    raw === 'mist-light' ||
    raw === 'carbon-dark' ||
    raw === 'soft-graphite'
  ) {
    return raw;
  }
  if (raw === 'dark') {
    return 'soft-graphite';
  }
  if (raw === 'light' || raw === 'warm-alabaster') {
    return 'fog-light';
  }
  return null;
}

export function readStoredTheme(): ThemeId | null {
  try {
    return parseStoredTheme(localStorage.getItem(THEME_STORAGE_KEY));
  } catch {
    return null;
  }
}

export function readRememberedLightVariant(fallback: LightThemeId = 'fog-light'): LightThemeId {
  try {
    return parseLightTheme(localStorage.getItem(LAST_LIGHT_KEY)) ?? fallback;
  } catch {
    return fallback;
  }
}

export function readRememberedDarkVariant(fallback: DarkThemeId = 'soft-graphite'): DarkThemeId {
  try {
    return parseDarkTheme(localStorage.getItem(LAST_DARK_KEY)) ?? fallback;
  } catch {
    return fallback;
  }
}

export function readThemePreference(): ThemePreference {
  const fixedTheme = readStoredTheme();
  const lightTheme = readRememberedLightVariant(
    fixedTheme !== null && !isDarkTheme(fixedTheme) ? fixedTheme : 'fog-light'
  );
  const darkTheme = readRememberedDarkVariant(
    fixedTheme !== null && isDarkTheme(fixedTheme) ? fixedTheme : 'soft-graphite'
  );
  return {
    mode: fixedTheme !== null ? 'fixed' : 'system',
    fixedTheme,
    lightTheme,
    darkTheme,
  };
}

export function resolveTheme(pref: ThemePreference, systemDark: boolean): ThemeId {
  if (pref.mode === 'fixed' && pref.fixedTheme !== null) {
    return pref.fixedTheme;
  }
  return systemDark ? pref.darkTheme : pref.lightTheme;
}

export function writeStoredTheme(theme: ThemeId): void {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, theme);
    if (isDarkTheme(theme)) {
      localStorage.setItem(LAST_DARK_KEY, theme);
    } else {
      localStorage.setItem(LAST_LIGHT_KEY, theme);
    }
  } catch {
    // Ignore storage errors in restricted browsing contexts
  }
}

export function writeStoredSystemMode(): void {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, SYSTEM_MODE_VALUE);
  } catch {
    // Ignore storage errors in restricted browsing contexts
  }
}

export function writeStoredVariant(kind: 'light' | 'dark', theme: ThemeId): void {
  try {
    localStorage.setItem(kind === 'dark' ? LAST_DARK_KEY : LAST_LIGHT_KEY, theme);
  } catch {
    // Ignore storage errors in restricted browsing contexts
  }
}

export function subscribeSystemDarkPreference(
  onChange: (nextSystemDark: boolean) => void
): (() => void) | undefined {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return undefined;
  }

  let mediaQuery: MediaQueryList | null = null;
  try {
    mediaQuery = window.matchMedia(DARK_MEDIA_QUERY);
  } catch {
    return undefined;
  }

  if (!mediaQuery) {
    return undefined;
  }

  const activeMediaQuery = mediaQuery;
  const handleChange = (event?: MediaQueryListEvent) => {
    onChange(Boolean(event?.matches ?? activeMediaQuery.matches));
  };

  if (typeof mediaQuery.addEventListener === 'function') {
    mediaQuery.addEventListener('change', handleChange);
    return () => {
      mediaQuery.removeEventListener('change', handleChange);
    };
  }

  if (typeof mediaQuery.addListener === 'function') {
    mediaQuery.addListener(handleChange);
    return () => {
      if (typeof mediaQuery.removeListener === 'function') {
        mediaQuery.removeListener(handleChange);
      }
    };
  }

  return undefined;
}
