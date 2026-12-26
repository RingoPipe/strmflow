import { useEffect, useState } from 'react';

function getMatches(query: string): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  try {
    return Boolean(window.matchMedia(query)?.matches);
  } catch {
    return false;
  }
}

export function useMediaQuery(query: string): boolean {
  const [matches, setMatches] = useState<boolean>(() => getMatches(query));

  useEffect(() => {
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
      setMatches(false);
      return;
    }
    let mql: MediaQueryList | null = null;
    try {
      mql = window.matchMedia(query);
    } catch {
      setMatches(false);
      return;
    }
    if (!mql) {
      setMatches(false);
      return;
    }
    const activeMql = mql;
    const update = () => setMatches(Boolean(activeMql.matches));
    update();
    if (typeof activeMql.addEventListener === 'function') {
      activeMql.addEventListener('change', update);
      return () => activeMql.removeEventListener('change', update);
    }
    if (typeof activeMql.addListener === 'function') {
      activeMql.addListener(update);
      return () => {
        if (typeof activeMql.removeListener === 'function') {
          activeMql.removeListener(update);
        }
      };
    }
    return undefined;
  }, [query]);

  return matches;
}

export function useIsMobile(): boolean {
  return useMediaQuery('(max-width: 767px)');
}
