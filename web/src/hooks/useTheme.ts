import { useCallback, useEffect, useState } from 'react';

const THEME_STORAGE_KEY = 'strmflow_theme';

export function useTheme() {
  const [dark, setDark] = useState<boolean>(() => {
    try {
      const saved = localStorage.getItem(THEME_STORAGE_KEY);
      return saved ? saved === 'dark' : false;
    } catch {
      return false;
    }
  });

  useEffect(() => {
    const root = document.documentElement;
    if (dark) {
      root.classList.add('dark');
      try {
        localStorage.setItem(THEME_STORAGE_KEY, 'dark');
      } catch {
        // Ignore storage errors in restricted browsing contexts
      }
    } else {
      root.classList.remove('dark');
      try {
        localStorage.setItem(THEME_STORAGE_KEY, 'light');
      } catch {
        // Ignore storage errors in restricted browsing contexts
      }
    }
  }, [dark]);

  const toggleDark = useCallback(() => {
    setDark((d) => !d);
  }, []);

  return { dark, setDark, toggleDark };
}
