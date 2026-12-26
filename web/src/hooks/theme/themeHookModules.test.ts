import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { THEME_SYNC_EVENT, runWithViewTransition } from './dom';
import type { ThemePreference } from './presets';
import { buildFixedThemePreference, deriveThemeState } from './themeState';
import { useTheme } from './useThemeHook';

interface MockMediaQueryController {
  dispatchChange: (matches: boolean) => void;
}

function installMatchMediaMock(initialMatches: boolean): MockMediaQueryController {
  let matches = initialMatches;
  const listeners = new Set<(event: MediaQueryListEvent) => void>();

  Object.defineProperty(window, 'matchMedia', {
    configurable: true,
    writable: true,
    value: vi.fn().mockImplementation((query: string) => ({
      get matches() {
        return matches;
      },
      media: query,
      onchange: null,
      addListener: vi.fn(),
      removeListener: vi.fn(),
      addEventListener: vi.fn((type: string, listener: EventListenerOrEventListenerObject) => {
        if (type === 'change' && typeof listener === 'function') {
          listeners.add(listener as (event: MediaQueryListEvent) => void);
        }
      }),
      removeEventListener: vi.fn((type: string, listener: EventListenerOrEventListenerObject) => {
        if (type === 'change' && typeof listener === 'function') {
          listeners.delete(listener as (event: MediaQueryListEvent) => void);
        }
      }),
      dispatchEvent: vi.fn(),
    })),
  });

  return {
    dispatchChange(nextMatches: boolean) {
      matches = nextMatches;
      const event = {
        matches: nextMatches,
        media: '(prefers-color-scheme: dark)',
      } as MediaQueryListEvent;
      for (const listener of listeners) {
        listener(event);
      }
    },
  };
}

describe('themeState helpers', () => {
  it('derives resolved theme, dark flag, and systemTheme in system and fixed modes', () => {
    const systemPref: ThemePreference = {
      mode: 'system',
      fixedTheme: null,
      lightTheme: 'mist-light',
      darkTheme: 'carbon-dark',
    };
    expect(deriveThemeState(systemPref, false)).toEqual({
      theme: 'mist-light',
      dark: false,
      systemTheme: 'mist-light',
    });
    expect(deriveThemeState(systemPref, true)).toEqual({
      theme: 'carbon-dark',
      dark: true,
      systemTheme: 'carbon-dark',
    });

    const fixedPref: ThemePreference = {
      mode: 'fixed',
      fixedTheme: 'carbon-dark',
      lightTheme: 'mist-light',
      darkTheme: 'carbon-dark',
    };
    expect(deriveThemeState(fixedPref, false)).toEqual({
      theme: 'carbon-dark',
      dark: true,
      systemTheme: 'mist-light',
    });
  });

  it('builds fixed preferences while preserving the opposite polarity variant', () => {
    const base: ThemePreference = {
      mode: 'system',
      fixedTheme: null,
      lightTheme: 'fog-light',
      darkTheme: 'soft-graphite',
    };

    expect(buildFixedThemePreference(base, 'mist-light')).toEqual({
      mode: 'fixed',
      fixedTheme: 'mist-light',
      lightTheme: 'mist-light',
      darkTheme: 'soft-graphite',
    });

    expect(buildFixedThemePreference(base, 'carbon-dark')).toEqual({
      mode: 'fixed',
      fixedTheme: 'carbon-dark',
      lightTheme: 'fog-light',
      darkTheme: 'carbon-dark',
    });
  });
});

describe('useThemeSync and useThemeActions edge cases', () => {
  const originalMatchMedia = window.matchMedia;

  beforeEach(() => {
    installMatchMediaMock(false);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
    document.documentElement.classList.remove('dark');
    document.documentElement.removeAttribute('data-theme');
    document.documentElement.removeAttribute('data-theme-mode');
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: originalMatchMedia,
    });
  });

  it('handles direct THEME_SYNC_EVENT payloads and ignores invalid details', () => {
    const { result } = renderHook(() => useTheme());
    expect(result.current.theme).toBe('fog-light');

    act(() => {
      window.dispatchEvent(new CustomEvent(THEME_SYNC_EVENT, { detail: 'invalid-theme' }));
    });
    expect(result.current.theme).toBe('fog-light');

    act(() => {
      window.dispatchEvent(new CustomEvent(THEME_SYNC_EVENT, { detail: 'carbon-dark' }));
    });
    expect(result.current.mode).toBe('fixed');
    expect(result.current.theme).toBe('carbon-dark');
    expect(result.current.darkTheme).toBe('carbon-dark');
    expect(result.current.lightTheme).toBe('fog-light');

    act(() => {
      window.dispatchEvent(new CustomEvent(THEME_SYNC_EVENT, { detail: 'mist-light' }));
    });
    expect(result.current.mode).toBe('fixed');
    expect(result.current.theme).toBe('mist-light');
    expect(result.current.lightTheme).toBe('mist-light');
    expect(result.current.darkTheme).toBe('carbon-dark');
  });

  it('adopts externally persisted fixed theme when OS color-scheme changes in system mode', () => {
    const media = installMatchMediaMock(false);
    const { result } = renderHook(() => useTheme());
    expect(result.current.mode).toBe('system');

    localStorage.setItem('strmflow_theme', 'carbon-dark');
    act(() => {
      media.dispatchChange(true);
    });

    expect(result.current.mode).toBe('fixed');
    expect(result.current.theme).toBe('carbon-dark');
    expect(result.current.darkTheme).toBe('carbon-dark');
    expect(result.current.systemDark).toBe(true);
  });

  it('ignores unrelated storage keys, updates theme meta tags, and cleans up legacy addListener matchMedia', () => {
    const themeColorMeta = document.createElement('meta');
    themeColorMeta.name = 'theme-color';
    const colorSchemeMeta = document.createElement('meta');
    colorSchemeMeta.name = 'color-scheme';
    document.head.append(themeColorMeta, colorSchemeMeta);

    const addListener = vi.fn();
    const removeListener = vi.fn();
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: vi.fn().mockImplementation((query: string) => ({
        matches: false,
        media: query,
        onchange: null,
        addListener,
        removeListener,
        dispatchEvent: vi.fn(),
      })),
    });

    try {
      const { result, unmount } = renderHook(() => useTheme());
      expect(colorSchemeMeta.getAttribute('content')).toBe('light dark');
      expect(addListener).toHaveBeenCalledTimes(1);

      // Unrelated storage key must not alter current theme state
      localStorage.setItem('strmflow_theme', 'carbon-dark');
      act(() => {
        window.dispatchEvent(new StorageEvent('storage', { key: 'unrelated_key' }));
      });
      expect(result.current.mode).toBe('system');
      expect(result.current.theme).toBe('fog-light');

      // Relevant storage key syncs preference and updates meta tags
      act(() => {
        window.dispatchEvent(new StorageEvent('storage', { key: 'strmflow_theme' }));
      });
      expect(result.current.mode).toBe('fixed');
      expect(result.current.theme).toBe('carbon-dark');
      expect(themeColorMeta.getAttribute('content')).toBe('#0f1013');
      expect(colorSchemeMeta.getAttribute('content')).toBe('dark');

      unmount();
      expect(removeListener).toHaveBeenCalledTimes(1);
    } finally {
      themeColorMeta.remove();
      colorSchemeMeta.remove();
    }
  });

  it('keeps system mode clean when setMode("system") is called with no prior fixed theme', () => {
    const { result } = renderHook(() => useTheme());
    expect(result.current.mode).toBe('system');

    act(() => {
      result.current.setMode('system');
    });

    expect(result.current.mode).toBe('system');
    expect(result.current.theme).toBe('fog-light');
    expect(localStorage.getItem('strmflow_theme')).toBe('system');
    expect(localStorage.getItem('strmflow_theme_last_light')).toBeNull();
    expect(localStorage.getItem('strmflow_theme_last_dark')).toBeNull();
  });

  it('updates light variant without triggering active theme change when dark theme is active', () => {
    installMatchMediaMock(true);
    const { result } = renderHook(() => useTheme());
    expect(result.current.theme).toBe('soft-graphite');

    act(() => {
      result.current.setLightTheme('mist-light');
    });

    expect(result.current.lightTheme).toBe('mist-light');
    expect(result.current.theme).toBe('soft-graphite');
    expect(localStorage.getItem('strmflow_theme_last_light')).toBe('mist-light');
  });

  it('does not double-commit when commit throws inside startViewTransition and skips transitions under reduced motion', () => {
    const doc = document as Omit<Document, 'startViewTransition'> & {
      startViewTransition?: (cb: () => void) => { finished?: Promise<unknown> };
    };
    const originalStartViewTransition = doc.startViewTransition;

    try {
      const commitThrow = vi.fn(() => {
        throw new Error('commit failed');
      });
      doc.startViewTransition = vi.fn((cb: () => void) => {
        cb();
        return { finished: Promise.resolve() };
      });

      expect(() => runWithViewTransition(commitThrow)).not.toThrow();
      expect(commitThrow).toHaveBeenCalledTimes(1);

      // Under prefers-reduced-motion: reduce, startViewTransition is bypassed
      const reducedSpy = vi.fn((cb: () => void) => {
        cb();
        return { finished: Promise.resolve() };
      });
      doc.startViewTransition = reducedSpy;
      installMatchMediaMock(true);

      const commitNormal = vi.fn();
      runWithViewTransition(commitNormal);
      expect(reducedSpy).not.toHaveBeenCalled();
      expect(commitNormal).toHaveBeenCalledTimes(1);
    } finally {
      doc.startViewTransition = originalStartViewTransition;
    }
  });
});
