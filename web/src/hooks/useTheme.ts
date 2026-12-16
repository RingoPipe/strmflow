import { type SetStateAction, useCallback, useEffect, useRef, useState } from 'react';
import { flushSync } from 'react-dom';
import { getBrandIcon, syncDocumentFavicon } from '../stores/brandIconStore';

export type ThemeId = 'fog-light' | 'mist-light' | 'carbon-dark' | 'soft-graphite';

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

const THEME_STORAGE_KEY = 'strmflow_theme';
const LAST_LIGHT_KEY = 'strmflow_theme_last_light';
const LAST_DARK_KEY = 'strmflow_theme_last_dark';
const THEME_SYNC_EVENT = 'strmflow:theme-change';
const DARK_MEDIA_QUERY = '(prefers-color-scheme: dark)';
const REDUCED_MOTION_MEDIA_QUERY = '(prefers-reduced-motion: reduce)';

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

export function isDarkTheme(id: ThemeId): boolean {
  return id === 'carbon-dark' || id === 'soft-graphite';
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

function readRememberedVariant(kind: 'light' | 'dark'): ThemeId {
  try {
    const raw = localStorage.getItem(kind === 'dark' ? LAST_DARK_KEY : LAST_LIGHT_KEY);
    if (kind === 'dark' && (raw === 'carbon-dark' || raw === 'soft-graphite')) {
      return raw;
    }
    if (kind === 'light' && (raw === 'fog-light' || raw === 'mist-light')) {
      return raw;
    }
  } catch {
    // Ignore storage access errors in restricted contexts
  }
  return kind === 'dark' ? 'soft-graphite' : 'fog-light';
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

function getSystemDarkPreference(): boolean {
  return matchesMediaQuery(DARK_MEDIA_QUERY);
}

function applyThemeToDocument(theme: ThemeId): void {
  const preset = getThemePreset(theme);
  document.documentElement.classList.toggle('dark', preset.isDark);
  document.documentElement.setAttribute('data-theme', preset.id);
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) {
    meta.setAttribute('content', preset.themeColor);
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

export function broadcastThemeChange(theme: ThemeId): void {
  writeStoredTheme(theme);
  runWithViewTransition(() => {
    applyThemeToDocument(theme);
    if (typeof window !== 'undefined') {
      window.dispatchEvent(new CustomEvent<ThemeId>(THEME_SYNC_EVENT, { detail: theme }));
    }
  });
}

export function useTheme() {
  const hasExplicitPreferenceRef = useRef<boolean>(readStoredTheme() !== null);

  const [theme, setThemeState] = useState<ThemeId>(() => {
    const saved = readStoredTheme();
    if (saved !== null) {
      return saved;
    }
    return getSystemDarkPreference() ? 'soft-graphite' : 'fog-light';
  });

  const themeRef = useRef<ThemeId>(theme);
  themeRef.current = theme;

  const dark = isDarkTheme(theme);

  useEffect(() => {
    applyThemeToDocument(theme);
  }, [theme]);

  useEffect(() => {
    if (typeof window === 'undefined') {
      return;
    }
    const handleSync = (event: Event) => {
      const next = parseStoredTheme((event as CustomEvent<ThemeId>).detail ?? null);
      if (!next) return;
      hasExplicitPreferenceRef.current = true;
      themeRef.current = next;
      setThemeState(next);
    };
    window.addEventListener(THEME_SYNC_EVENT, handleSync);
    return () => {
      window.removeEventListener(THEME_SYNC_EVENT, handleSync);
    };
  }, []);

  useEffect(() => {
    if (hasExplicitPreferenceRef.current) {
      return;
    }
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      return;
    }

    let mediaQuery: MediaQueryList | null = null;
    try {
      mediaQuery = window.matchMedia(DARK_MEDIA_QUERY);
    } catch {
      return;
    }

    if (!mediaQuery || typeof mediaQuery.addEventListener !== 'function') {
      return;
    }

    const handleChange = (event: MediaQueryListEvent) => {
      if (hasExplicitPreferenceRef.current || readStoredTheme() !== null) {
        return;
      }
      const next: ThemeId = event.matches ? 'soft-graphite' : 'fog-light';
      themeRef.current = next;
      setThemeState(next);
    };

    mediaQuery.addEventListener('change', handleChange);
    return () => {
      mediaQuery.removeEventListener('change', handleChange);
    };
  }, []);

  const setTheme = useCallback((nextTheme: ThemeId) => {
    hasExplicitPreferenceRef.current = true;
    themeRef.current = nextTheme;
    writeStoredTheme(nextTheme);
    const commit = () => {
      setThemeState(nextTheme);
      applyThemeToDocument(nextTheme);
      if (typeof window !== 'undefined') {
        window.dispatchEvent(new CustomEvent<ThemeId>(THEME_SYNC_EVENT, { detail: nextTheme }));
      }
    };
    runWithViewTransition(commit);
  }, []);

  const setDark = useCallback((value: SetStateAction<boolean>) => {
    hasExplicitPreferenceRef.current = true;
    const nextIsDark = typeof value === 'function' ? value(isDarkTheme(themeRef.current)) : value;
    const nextTheme = readRememberedVariant(nextIsDark ? 'dark' : 'light');
    themeRef.current = nextTheme;
    writeStoredTheme(nextTheme);
    const commit = () => {
      setThemeState(nextTheme);
      applyThemeToDocument(nextTheme);
      if (typeof window !== 'undefined') {
        window.dispatchEvent(new CustomEvent<ThemeId>(THEME_SYNC_EVENT, { detail: nextTheme }));
      }
    };
    runWithViewTransition(commit);
  }, []);

  const toggleDark = useCallback(() => {
    setDark((isCurrentlyDark) => !isCurrentlyDark);
  }, [setDark]);

  return { dark, theme, setTheme, setDark, toggleDark };
}
