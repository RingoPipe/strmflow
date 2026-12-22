import { type SetStateAction, useCallback, useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { getBrandIcon, syncDocumentFavicon } from '../stores/brandIconStore';

export type LightThemeId = 'fog-light' | 'mist-light';
export type DarkThemeId = 'carbon-dark' | 'soft-graphite';
export type ThemeId = LightThemeId | DarkThemeId;
export type ThemeMode = 'system' | 'fixed';

export interface ThemePresetMeta {
  id: ThemeId;
  name: string;
  desc: string;
  isDark: boolean;
  themeColor: string;
  swatches: {
    bg: string;
    rail: string;
    card: string;
    accent: string;
  };
}

export const THEME_PRESETS: readonly ThemePresetMeta[] = [
  {
    id: 'fog-light',
    name: '浅灰白',
    desc: '纯中性浅灰阶梯，清爽利落',
    isDark: false,
    themeColor: '#fafafa',
    swatches: { bg: '#fafafa', rail: '#f4f4f5', card: '#ffffff', accent: '#171719' },
  },
  {
    id: 'mist-light',
    name: '柔雾白',
    desc: '清透矿石雾白，轻盈舒缓',
    isDark: false,
    themeColor: '#f7faf8',
    swatches: { bg: '#f7faf8', rail: '#f0f4f2', card: '#ffffff', accent: '#141816' },
  },
  {
    id: 'carbon-dark',
    name: '深邃炭',
    desc: '中性深黑曜，高对比低眩光',
    isDark: true,
    themeColor: '#0f1013',
    swatches: { bg: '#0f1013', rail: '#141519', card: '#1a1b20', accent: '#ebecf0' },
  },
  {
    id: 'soft-graphite',
    name: '石墨暗',
    desc: '低疲劳中性石墨灰，长时护眼',
    isDark: true,
    themeColor: '#131417',
    swatches: { bg: '#131417', rail: '#17181c', card: '#1c1e23', accent: '#eaedf2' },
  },
];

export const LIGHT_THEME_PRESETS: readonly ThemePresetMeta[] = THEME_PRESETS.filter(
  (preset) => !preset.isDark
);

export const DARK_THEME_PRESETS: readonly ThemePresetMeta[] = THEME_PRESETS.filter(
  (preset) => preset.isDark
);

const THEME_STORAGE_KEY = 'strmflow_theme';
const LAST_LIGHT_KEY = 'strmflow_theme_last_light';
const LAST_DARK_KEY = 'strmflow_theme_last_dark';
const SYSTEM_MODE_VALUE = 'system';
const THEME_SYNC_EVENT = 'strmflow:theme-change';
const DARK_MEDIA_QUERY = '(prefers-color-scheme: dark)';
const REDUCED_MOTION_MEDIA_QUERY = '(prefers-reduced-motion: reduce)';

interface ThemePreference {
  mode: ThemeMode;
  fixedTheme: ThemeId | null;
  lightTheme: LightThemeId;
  darkTheme: DarkThemeId;
}

let activeSyncPreference: ThemePreference | null = null;

type DocumentWithViewTransition = Document & {
  startViewTransition?: (updateCallback: () => void) => { finished?: Promise<unknown> } | void;
};

function matchesMediaQuery(query: string): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  try {
    return Boolean(window.matchMedia(query)?.matches);
  } catch {
    return false;
  }
}

export function getThemePreset(id: ThemeId): ThemePresetMeta {
  return THEME_PRESETS.find((item) => item.id === id) ?? THEME_PRESETS[0];
}

export function isDarkTheme(id: ThemeId): id is DarkThemeId {
  return id === 'carbon-dark' || id === 'soft-graphite';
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

function parseStoredTheme(raw: string | null): ThemeId | null {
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

function readStoredTheme(): ThemeId | null {
  try {
    return parseStoredTheme(localStorage.getItem(THEME_STORAGE_KEY));
  } catch {
    return null;
  }
}

function readRememberedLightVariant(fallback: LightThemeId = 'fog-light'): LightThemeId {
  try {
    return parseLightTheme(localStorage.getItem(LAST_LIGHT_KEY)) ?? fallback;
  } catch {
    return fallback;
  }
}

function readRememberedDarkVariant(fallback: DarkThemeId = 'soft-graphite'): DarkThemeId {
  try {
    return parseDarkTheme(localStorage.getItem(LAST_DARK_KEY)) ?? fallback;
  } catch {
    return fallback;
  }
}

function readThemePreference(): ThemePreference {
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

function resolveTheme(pref: ThemePreference, systemDark: boolean): ThemeId {
  if (pref.mode === 'fixed' && pref.fixedTheme !== null) {
    return pref.fixedTheme;
  }
  return systemDark ? pref.darkTheme : pref.lightTheme;
}

function writeStoredTheme(theme: ThemeId): void {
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

function writeStoredSystemMode(): void {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, SYSTEM_MODE_VALUE);
  } catch {
    // Ignore storage errors in restricted browsing contexts
  }
}

function writeStoredVariant(kind: 'light' | 'dark', theme: ThemeId): void {
  try {
    localStorage.setItem(kind === 'dark' ? LAST_DARK_KEY : LAST_LIGHT_KEY, theme);
  } catch {
    // Ignore storage errors in restricted browsing contexts
  }
}

function getSystemDarkPreference(): boolean {
  return matchesMediaQuery(DARK_MEDIA_QUERY);
}

function applyThemeToDocument(theme: ThemeId, mode: ThemeMode = 'fixed'): void {
  const preset = getThemePreset(theme);
  document.documentElement.classList.toggle('dark', preset.isDark);
  document.documentElement.setAttribute('data-theme', preset.id);
  document.documentElement.setAttribute('data-theme-mode', mode);
  const themeColorMeta = document.querySelector('meta[name="theme-color"]');
  if (themeColorMeta) {
    themeColorMeta.setAttribute('content', preset.themeColor);
  }
  const colorSchemeMeta = document.querySelector('meta[name="color-scheme"]');
  if (colorSchemeMeta) {
    colorSchemeMeta.setAttribute(
      'content',
      mode === 'system' ? 'light dark' : preset.isDark ? 'dark' : 'light'
    );
  }
  syncDocumentFavicon(getBrandIcon(), preset.isDark);
}

function runWithViewTransition(commit: () => void): void {
  const doc = typeof document !== 'undefined' ? (document as DocumentWithViewTransition) : null;
  if (
    doc &&
    typeof doc.startViewTransition === 'function' &&
    !matchesMediaQuery(REDUCED_MOTION_MEDIA_QUERY)
  ) {
    try {
      const transition = doc.startViewTransition(() => {
        flushSync(commit);
      });
      if (transition && typeof transition === 'object' && transition.finished) {
        void transition.finished.catch(() => {});
      }
      return;
    } catch {
      // Fall through to synchronous update when View Transitions API throws
    }
  }
  commit();
}

function dispatchThemeSync(nextPref: ThemePreference, resolvedTheme: ThemeId): void {
  if (typeof window === 'undefined') {
    return;
  }
  activeSyncPreference = nextPref;
  try {
    window.dispatchEvent(new CustomEvent<ThemeId>(THEME_SYNC_EVENT, { detail: resolvedTheme }));
  } finally {
    activeSyncPreference = null;
  }
}

export function broadcastThemeChange(theme: ThemeId): void {
  writeStoredTheme(theme);
  const nextPref: ThemePreference = {
    mode: 'fixed',
    fixedTheme: theme,
    lightTheme: isDarkTheme(theme) ? readRememberedLightVariant() : theme,
    darkTheme: isDarkTheme(theme) ? theme : readRememberedDarkVariant(),
  };
  runWithViewTransition(() => {
    applyThemeToDocument(theme, 'fixed');
    dispatchThemeSync(nextPref, theme);
  });
}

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
      if (activeSyncPreference) {
        prefRef.current = activeSyncPreference;
        setPref(activeSyncPreference);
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
      if (
        event.key !== null &&
        event.key !== THEME_STORAGE_KEY &&
        event.key !== LAST_LIGHT_KEY &&
        event.key !== LAST_DARK_KEY
      ) {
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
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      return;
    }

    let mediaQuery: MediaQueryList | null = null;
    try {
      mediaQuery = window.matchMedia(DARK_MEDIA_QUERY);
    } catch {
      return;
    }

    if (!mediaQuery) {
      return;
    }

    const handleChange = (event: MediaQueryListEvent) => {
      const nextSystemDark = Boolean(event.matches);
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
