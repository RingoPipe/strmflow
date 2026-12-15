import { type SetStateAction, useCallback, useEffect, useRef, useState } from 'react';
import { getBrandIcon, syncDocumentFavicon } from '../stores/brandIconStore';

const THEME_STORAGE_KEY = 'strmflow_theme';
const DARK_MEDIA_QUERY = '(prefers-color-scheme: dark)';
const LIGHT_THEME_COLOR = '#f4f6f9';
const DARK_THEME_COLOR = '#16181d';

type StoredTheme = 'dark' | 'light' | null;

function readStoredTheme(): StoredTheme {
  try {
    const saved = localStorage.getItem(THEME_STORAGE_KEY);
    if (saved === 'dark' || saved === 'light') {
      return saved;
    }
    return null;
  } catch {
    return null;
  }
}

function writeStoredTheme(isDark: boolean): void {
  try {
    localStorage.setItem(THEME_STORAGE_KEY, isDark ? 'dark' : 'light');
  } catch {
    // Ignore storage errors in restricted browsing contexts
  }
}

function getSystemDarkPreference(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  try {
    return Boolean(window.matchMedia(DARK_MEDIA_QUERY)?.matches);
  } catch {
    return false;
  }
}

function applyThemeToDocument(isDark: boolean): void {
  document.documentElement.classList.toggle('dark', isDark);
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) {
    meta.setAttribute('content', isDark ? DARK_THEME_COLOR : LIGHT_THEME_COLOR);
  }
  syncDocumentFavicon(getBrandIcon(), isDark);
}

export function useTheme() {
  const hasExplicitPreferenceRef = useRef<boolean>(readStoredTheme() !== null);

  const [dark, setDarkState] = useState<boolean>(() => {
    const saved = readStoredTheme();
    if (saved !== null) {
      return saved === 'dark';
    }
    return getSystemDarkPreference();
  });

  useEffect(() => {
    applyThemeToDocument(dark);
  }, [dark]);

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
      setDarkState(event.matches);
    };

    mediaQuery.addEventListener('change', handleChange);
    return () => {
      mediaQuery.removeEventListener('change', handleChange);
    };
  }, []);

  const setDark = useCallback((value: SetStateAction<boolean>) => {
    hasExplicitPreferenceRef.current = true;
    setDarkState((prev) => {
      const next = typeof value === 'function' ? value(prev) : value;
      writeStoredTheme(next);
      return next;
    });
  }, []);

  const toggleDark = useCallback(() => {
    setDark((d) => !d);
  }, [setDark]);

  return { dark, setDark, toggleDark };
}
