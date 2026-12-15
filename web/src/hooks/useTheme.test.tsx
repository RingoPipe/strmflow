import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { useTheme } from './useTheme';

interface MockMediaQueryController {
  dispatchChange: (matches: boolean) => void;
  addEventListener: ReturnType<typeof vi.fn>;
  removeEventListener: ReturnType<typeof vi.fn>;
}

function installMatchMediaMock(initialMatches: boolean): MockMediaQueryController {
  let matches = initialMatches;
  const listeners = new Set<(event: MediaQueryListEvent) => void>();
  const addEventListener = vi.fn((type: string, listener: EventListenerOrEventListenerObject) => {
    if (type === 'change' && typeof listener === 'function') {
      listeners.add(listener as (event: MediaQueryListEvent) => void);
    }
  });
  const removeEventListener = vi.fn(
    (type: string, listener: EventListenerOrEventListenerObject) => {
      if (type === 'change' && typeof listener === 'function') {
        listeners.delete(listener as (event: MediaQueryListEvent) => void);
      }
    }
  );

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
      addEventListener,
      removeEventListener,
      dispatchEvent: vi.fn(),
    })),
  });

  return {
    addEventListener,
    removeEventListener,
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

describe('useTheme', () => {
  const originalMatchMedia = window.matchMedia;
  let themeColorMeta: HTMLMetaElement;

  beforeEach(() => {
    themeColorMeta = document.createElement('meta');
    themeColorMeta.setAttribute('name', 'theme-color');
    themeColorMeta.setAttribute('content', '#f4f6f9');
    document.head.appendChild(themeColorMeta);
    installMatchMediaMock(false);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
    document.documentElement.classList.remove('dark');
    themeColorMeta.remove();
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: originalMatchMedia,
    });
  });

  it('initializes from localStorage and toggles dark class + storage persistence', () => {
    localStorage.setItem('strmflow_theme', 'dark');
    const { result } = renderHook(() => useTheme());

    expect(result.current.dark).toBe(true);
    expect(document.documentElement.classList.contains('dark')).toBe(true);
    expect(themeColorMeta.getAttribute('content')).toBe('#16181d');

    act(() => {
      result.current.toggleDark();
    });
    expect(result.current.dark).toBe(false);
    expect(document.documentElement.classList.contains('dark')).toBe(false);
    expect(themeColorMeta.getAttribute('content')).toBe('#f4f6f9');
    expect(localStorage.getItem('strmflow_theme')).toBe('light');
  });

  it('defaults to dark OS preference when localStorage is empty without writing to storage', () => {
    installMatchMediaMock(true);
    const { result } = renderHook(() => useTheme());

    expect(result.current.dark).toBe(true);
    expect(document.documentElement.classList.contains('dark')).toBe(true);
    expect(themeColorMeta.getAttribute('content')).toBe('#16181d');
    expect(localStorage.getItem('strmflow_theme')).toBeNull();
  });

  it('defaults to light OS preference when localStorage is empty without writing to storage', () => {
    installMatchMediaMock(false);
    const { result } = renderHook(() => useTheme());

    expect(result.current.dark).toBe(false);
    expect(document.documentElement.classList.contains('dark')).toBe(false);
    expect(themeColorMeta.getAttribute('content')).toBe('#f4f6f9');
    expect(localStorage.getItem('strmflow_theme')).toBeNull();
  });

  it('treats unknown localStorage theme values as unset and falls back to OS preference', () => {
    localStorage.setItem('strmflow_theme', 'sepia');
    installMatchMediaMock(true);
    const { result } = renderHook(() => useTheme());

    expect(result.current.dark).toBe(true);
    expect(document.documentElement.classList.contains('dark')).toBe(true);
    expect(localStorage.getItem('strmflow_theme')).toBe('sepia');
  });

  it('reacts to live OS color-scheme changes until an explicit user override is saved', () => {
    const media = installMatchMediaMock(false);
    const { result, unmount } = renderHook(() => useTheme());

    expect(result.current.dark).toBe(false);
    expect(localStorage.getItem('strmflow_theme')).toBeNull();

    act(() => {
      media.dispatchChange(true);
    });
    expect(result.current.dark).toBe(true);
    expect(document.documentElement.classList.contains('dark')).toBe(true);
    expect(themeColorMeta.getAttribute('content')).toBe('#16181d');
    expect(localStorage.getItem('strmflow_theme')).toBeNull();

    act(() => {
      media.dispatchChange(false);
    });
    expect(result.current.dark).toBe(false);
    expect(document.documentElement.classList.contains('dark')).toBe(false);
    expect(themeColorMeta.getAttribute('content')).toBe('#f4f6f9');

    act(() => {
      result.current.toggleDark();
    });
    expect(result.current.dark).toBe(true);
    expect(localStorage.getItem('strmflow_theme')).toBe('dark');

    act(() => {
      media.dispatchChange(false);
    });
    expect(result.current.dark).toBe(true);
    expect(document.documentElement.classList.contains('dark')).toBe(true);

    unmount();
    expect(media.removeEventListener).toHaveBeenCalledWith('change', expect.any(Function));
  });

  it('persists explicit preference via setDark with boolean value', () => {
    installMatchMediaMock(false);
    const { result } = renderHook(() => useTheme());

    act(() => {
      result.current.setDark(true);
    });
    expect(result.current.dark).toBe(true);
    expect(localStorage.getItem('strmflow_theme')).toBe('dark');
  });

  it('falls back safely when localStorage and matchMedia are unavailable or throw', () => {
    vi.spyOn(localStorage, 'getItem').mockImplementation(() => {
      throw new Error('storage blocked');
    });
    vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
      throw new Error('storage blocked');
    });
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: undefined,
    });

    const { result } = renderHook(() => useTheme());
    expect(result.current.dark).toBe(false);
    expect(document.documentElement.classList.contains('dark')).toBe(false);

    act(() => {
      result.current.toggleDark();
    });
    expect(result.current.dark).toBe(true);
    expect(document.documentElement.classList.contains('dark')).toBe(true);
  });

  it('falls back safely when matchMedia throws an error', () => {
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: vi.fn(() => {
        throw new Error('matchMedia failed');
      }),
    });

    const { result } = renderHook(() => useTheme());
    expect(result.current.dark).toBe(false);
    expect(document.documentElement.classList.contains('dark')).toBe(false);
  });

  it('uses View Transitions API on toggle when supported and falls back on reduced motion or error', () => {
    const originalDescriptor = Object.getOwnPropertyDescriptor(document, 'startViewTransition');
    const startViewTransition = vi.fn((cb: () => void) => cb());
    Object.defineProperty(document, 'startViewTransition', {
      configurable: true,
      writable: true,
      value: startViewTransition,
    });
    installMatchMediaMock(false);

    try {
      const { result } = renderHook(() => useTheme());
      act(() => {
        result.current.toggleDark();
      });
      expect(startViewTransition).toHaveBeenCalledTimes(1);
      expect(result.current.dark).toBe(true);

      // Reduced motion bypasses startViewTransition
      Object.defineProperty(window, 'matchMedia', {
        configurable: true,
        writable: true,
        value: vi.fn((query: string) => ({
          matches: query === '(prefers-reduced-motion: reduce)',
          media: query,
          addEventListener: vi.fn(),
          removeEventListener: vi.fn(),
        })),
      });
      act(() => {
        result.current.toggleDark();
      });
      expect(startViewTransition).toHaveBeenCalledTimes(1);
      expect(result.current.dark).toBe(false);

      // Thrown error from startViewTransition falls back safely
      installMatchMediaMock(false);
      startViewTransition.mockImplementationOnce(() => {
        throw new Error('transition unsupported');
      });
      act(() => {
        result.current.toggleDark();
      });
      expect(result.current.dark).toBe(true);
    } finally {
      if (originalDescriptor) {
        Object.defineProperty(document, 'startViewTransition', originalDescriptor);
      } else {
        Reflect.deleteProperty(document, 'startViewTransition');
      }
    }
  });
});
