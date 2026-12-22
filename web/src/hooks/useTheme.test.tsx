import { StrictMode } from 'react';
import { act, render, renderHook, screen } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { broadcastThemeChange, useTheme } from './useTheme';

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
  let colorSchemeMeta: HTMLMetaElement;

  beforeEach(() => {
    themeColorMeta = document.createElement('meta');
    themeColorMeta.setAttribute('name', 'theme-color');
    themeColorMeta.setAttribute('content', '#fafafa');
    document.head.appendChild(themeColorMeta);
    colorSchemeMeta = document.createElement('meta');
    colorSchemeMeta.setAttribute('name', 'color-scheme');
    colorSchemeMeta.setAttribute('content', 'light dark');
    document.head.appendChild(colorSchemeMeta);
    installMatchMediaMock(false);
  });

  afterEach(() => {
    vi.restoreAllMocks();
    localStorage.clear();
    document.documentElement.classList.remove('dark');
    document.documentElement.removeAttribute('data-theme');
    document.documentElement.removeAttribute('data-theme-mode');
    themeColorMeta.remove();
    colorSchemeMeta.remove();
    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: originalMatchMedia,
    });
  });

  it('migrates legacy dark storage and toggles between light and dark presets', () => {
    localStorage.setItem('strmflow_theme', 'dark');
    const { result } = renderHook(() => useTheme());

    expect(result.current.dark).toBe(true);
    expect(result.current.theme).toBe('soft-graphite');
    expect(document.documentElement.classList.contains('dark')).toBe(true);
    expect(document.documentElement.getAttribute('data-theme')).toBe('soft-graphite');
    expect(themeColorMeta.getAttribute('content')).toBe('#131417');

    act(() => {
      result.current.toggleDark();
    });
    expect(result.current.dark).toBe(false);
    expect(result.current.theme).toBe('fog-light');
    expect(document.documentElement.classList.contains('dark')).toBe(false);
    expect(document.documentElement.getAttribute('data-theme')).toBe('fog-light');
    expect(themeColorMeta.getAttribute('content')).toBe('#fafafa');
    expect(localStorage.getItem('strmflow_theme')).toBe('fog-light');
  });

  it('migrates legacy warm-alabaster storage to fog-light default', () => {
    localStorage.setItem('strmflow_theme', 'warm-alabaster');
    const { result } = renderHook(() => useTheme());

    expect(result.current.dark).toBe(false);
    expect(result.current.theme).toBe('fog-light');
    expect(document.documentElement.getAttribute('data-theme')).toBe('fog-light');
    expect(themeColorMeta.getAttribute('content')).toBe('#fafafa');
  });

  it('supports selecting all 4 theme presets and remembers preferred light/dark variants on toggle', () => {
    const { result } = renderHook(() => useTheme());

    act(() => {
      result.current.setTheme('mist-light');
    });
    expect(result.current.theme).toBe('mist-light');
    expect(result.current.dark).toBe(false);
    expect(themeColorMeta.getAttribute('content')).toBe('#f7faf8');

    act(() => {
      result.current.setTheme('soft-graphite');
    });
    expect(result.current.theme).toBe('soft-graphite');
    expect(result.current.dark).toBe(true);
    expect(themeColorMeta.getAttribute('content')).toBe('#131417');

    act(() => {
      result.current.toggleDark();
    });
    expect(result.current.theme).toBe('mist-light');

    act(() => {
      result.current.toggleDark();
    });
    expect(result.current.theme).toBe('soft-graphite');

    act(() => {
      broadcastThemeChange('carbon-dark');
    });
    expect(result.current.theme).toBe('carbon-dark');
    expect(themeColorMeta.getAttribute('content')).toBe('#0f1013');
  });

  it('defaults to dark OS preference when localStorage is empty without writing to storage', () => {
    installMatchMediaMock(true);
    const { result } = renderHook(() => useTheme());

    expect(result.current.dark).toBe(true);
    expect(result.current.theme).toBe('soft-graphite');
    expect(document.documentElement.classList.contains('dark')).toBe(true);
    expect(themeColorMeta.getAttribute('content')).toBe('#131417');
    expect(localStorage.getItem('strmflow_theme')).toBeNull();
  });

  it('defaults to light OS preference when localStorage is empty without writing to storage', () => {
    installMatchMediaMock(false);
    const { result } = renderHook(() => useTheme());

    expect(result.current.dark).toBe(false);
    expect(result.current.theme).toBe('fog-light');
    expect(document.documentElement.classList.contains('dark')).toBe(false);
    expect(themeColorMeta.getAttribute('content')).toBe('#fafafa');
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
    expect(themeColorMeta.getAttribute('content')).toBe('#131417');
    expect(localStorage.getItem('strmflow_theme')).toBeNull();

    act(() => {
      media.dispatchChange(false);
    });
    expect(result.current.dark).toBe(false);
    expect(document.documentElement.classList.contains('dark')).toBe(false);
    expect(themeColorMeta.getAttribute('content')).toBe('#fafafa');

    act(() => {
      result.current.toggleDark();
    });
    expect(result.current.dark).toBe(true);
    expect(localStorage.getItem('strmflow_theme')).toBe('soft-graphite');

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
    expect(localStorage.getItem('strmflow_theme')).toBe('soft-graphite');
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
    const startViewTransition = vi.fn((cb: () => void) => {
      cb();
      return { finished: Promise.reject(new Error('aborted')) };
    });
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

  it('flushes React DOM updates synchronously inside startViewTransition across concurrent consumers', () => {
    const originalDescriptor = Object.getOwnPropertyDescriptor(document, 'startViewTransition');
    const snapshotThemes: Array<{
      primary: string | null;
      secondary: string | null;
      attr: string | null;
    }> = [];

    const startViewTransition = vi.fn((cb: () => void) => {
      cb();
      snapshotThemes.push({
        primary: screen.getByTestId('theme-primary').textContent,
        secondary: screen.getByTestId('theme-secondary').textContent,
        attr: document.documentElement.getAttribute('data-theme'),
      });
      return { finished: Promise.resolve() };
    });

    Object.defineProperty(document, 'startViewTransition', {
      configurable: true,
      writable: true,
      value: startViewTransition,
    });
    installMatchMediaMock(false);

    function PrimaryThemeConsumer() {
      const { theme, toggleDark, setTheme } = useTheme();
      return (
        <div>
          <span data-testid="theme-primary">{theme}</span>
          <button type="button" onClick={toggleDark}>
            toggle
          </button>
          <button type="button" onClick={() => setTheme('carbon-dark')}>
            carbon
          </button>
        </div>
      );
    }

    function SecondaryThemeConsumer() {
      const { theme } = useTheme();
      return <span data-testid="theme-secondary">{theme}</span>;
    }

    try {
      render(
        <>
          <PrimaryThemeConsumer />
          <SecondaryThemeConsumer />
        </>
      );

      expect(screen.getByTestId('theme-primary')).toHaveTextContent('fog-light');
      expect(screen.getByTestId('theme-secondary')).toHaveTextContent('fog-light');

      act(() => {
        screen.getByRole('button', { name: 'toggle' }).click();
      });

      expect(snapshotThemes[0]).toEqual({
        primary: 'soft-graphite',
        secondary: 'soft-graphite',
        attr: 'soft-graphite',
      });

      act(() => {
        screen.getByRole('button', { name: 'carbon' }).click();
      });

      expect(snapshotThemes[1]).toEqual({
        primary: 'carbon-dark',
        secondary: 'carbon-dark',
        attr: 'carbon-dark',
      });
    } finally {
      if (originalDescriptor) {
        Object.defineProperty(document, 'startViewTransition', originalDescriptor);
      } else {
        Reflect.deleteProperty(document, 'startViewTransition');
      }
    }
  });

  it('keeps setDark and toggleDark pure under React StrictMode without duplicate storage or event side effects', () => {
    installMatchMediaMock(false);
    const setItemSpy = vi.spyOn(localStorage, 'setItem');
    const themeEvents: string[] = [];
    const onThemeChange = (event: Event) => {
      themeEvents.push((event as CustomEvent<string>).detail);
    };
    window.addEventListener('strmflow:theme-change', onThemeChange);

    function StrictThemeControl() {
      const { theme, toggleDark, setDark } = useTheme();
      return (
        <div>
          <span data-testid="strict-theme">{theme}</span>
          <button type="button" onClick={toggleDark}>
            strict-toggle
          </button>
          <button type="button" onClick={() => setDark(false)}>
            strict-light
          </button>
        </div>
      );
    }

    try {
      render(
        <StrictMode>
          <StrictThemeControl />
        </StrictMode>
      );

      setItemSpy.mockClear();
      themeEvents.length = 0;

      act(() => {
        screen.getByRole('button', { name: 'strict-toggle' }).click();
      });

      expect(screen.getByTestId('strict-theme')).toHaveTextContent('soft-graphite');
      expect(setItemSpy).toHaveBeenCalledTimes(2);
      expect(setItemSpy).toHaveBeenNthCalledWith(1, 'strmflow_theme', 'soft-graphite');
      expect(setItemSpy).toHaveBeenNthCalledWith(2, 'strmflow_theme_last_dark', 'soft-graphite');
      expect(themeEvents).toEqual(['soft-graphite']);

      setItemSpy.mockClear();
      themeEvents.length = 0;

      act(() => {
        screen.getByRole('button', { name: 'strict-light' }).click();
      });

      expect(screen.getByTestId('strict-theme')).toHaveTextContent('fog-light');
      expect(setItemSpy).toHaveBeenCalledTimes(2);
      expect(setItemSpy).toHaveBeenNthCalledWith(1, 'strmflow_theme', 'fog-light');
      expect(setItemSpy).toHaveBeenNthCalledWith(2, 'strmflow_theme_last_light', 'fog-light');
      expect(themeEvents).toEqual(['fog-light']);
    } finally {
      window.removeEventListener('strmflow:theme-change', onThemeChange);
    }
  });

  it('supports system mode with custom daytime/nighttime presets, switching back from fixed mode, and color-scheme meta sync', () => {
    const media = installMatchMediaMock(false);
    const { result } = renderHook(() => useTheme());

    expect(result.current.mode).toBe('system');
    expect(result.current.systemDark).toBe(false);
    expect(result.current.lightTheme).toBe('fog-light');
    expect(result.current.darkTheme).toBe('soft-graphite');
    expect(result.current.theme).toBe('fog-light');
    expect(colorSchemeMeta.getAttribute('content')).toBe('light dark');

    // Configure custom daytime & nighttime presets while in system mode
    act(() => {
      result.current.setLightTheme('mist-light');
    });
    expect(result.current.mode).toBe('system');
    expect(result.current.lightTheme).toBe('mist-light');
    expect(result.current.theme).toBe('mist-light');
    expect(localStorage.getItem('strmflow_theme_last_light')).toBe('mist-light');

    // Pre-selecting nighttime preset during daytime persists without changing current active light theme
    act(() => {
      result.current.setDarkTheme('carbon-dark');
    });
    expect(result.current.mode).toBe('system');
    expect(result.current.darkTheme).toBe('carbon-dark');
    expect(result.current.theme).toBe('mist-light');
    expect(localStorage.getItem('strmflow_theme_last_dark')).toBe('carbon-dark');

    // OS switches to dark -> activates custom nighttime preset
    act(() => {
      media.dispatchChange(true);
    });
    expect(result.current.systemDark).toBe(true);
    expect(result.current.theme).toBe('carbon-dark');
    expect(result.current.dark).toBe(true);
    expect(document.documentElement.getAttribute('data-theme-mode')).toBe('system');

    // Switch to fixed mode -> locks current resolved theme and sets explicit color-scheme
    act(() => {
      result.current.setMode('fixed');
    });
    expect(result.current.mode).toBe('fixed');
    expect(result.current.theme).toBe('carbon-dark');
    expect(localStorage.getItem('strmflow_theme')).toBe('carbon-dark');
    expect(colorSchemeMeta.getAttribute('content')).toBe('dark');

    // OS switches back to light while fixed -> theme stays locked
    act(() => {
      media.dispatchChange(false);
    });
    expect(result.current.systemDark).toBe(false);
    expect(result.current.theme).toBe('carbon-dark');

    // Switch back to system mode -> immediately resolves to custom daytime preset & restores live OS tracking
    act(() => {
      result.current.setMode('system');
    });
    expect(result.current.mode).toBe('system');
    expect(result.current.theme).toBe('mist-light');
    expect(localStorage.getItem('strmflow_theme')).toBe('system');
    expect(colorSchemeMeta.getAttribute('content')).toBe('light dark');

    act(() => {
      media.dispatchChange(true);
    });
    expect(result.current.theme).toBe('carbon-dark');

    // Changing nighttime preset while OS is dark updates active theme immediately
    act(() => {
      result.current.setDarkTheme('soft-graphite');
    });
    expect(result.current.theme).toBe('soft-graphite');
  });

  it('syncs theme preferences across browser tabs via storage events', () => {
    installMatchMediaMock(true);
    const { result } = renderHook(() => useTheme());
    expect(result.current.mode).toBe('system');
    expect(result.current.theme).toBe('soft-graphite');

    // Unrelated storage keys are ignored
    act(() => {
      window.dispatchEvent(new StorageEvent('storage', { key: 'unrelated_key' }));
    });
    expect(result.current.theme).toBe('soft-graphite');

    // Another tab switches to a fixed light theme
    localStorage.setItem('strmflow_theme', 'mist-light');
    localStorage.setItem('strmflow_theme_last_light', 'mist-light');
    act(() => {
      window.dispatchEvent(new StorageEvent('storage', { key: 'strmflow_theme' }));
    });
    expect(result.current.mode).toBe('fixed');
    expect(result.current.theme).toBe('mist-light');
    expect(colorSchemeMeta.getAttribute('content')).toBe('light');

    // Another tab restores system mode with carbon-dark night preset
    localStorage.setItem('strmflow_theme', 'system');
    localStorage.setItem('strmflow_theme_last_dark', 'carbon-dark');
    act(() => {
      window.dispatchEvent(new StorageEvent('storage', { key: 'strmflow_theme' }));
    });
    expect(result.current.mode).toBe('system');
    expect(result.current.darkTheme).toBe('carbon-dark');
    expect(result.current.theme).toBe('carbon-dark');
  });

  it('exposes OS-resolved systemTheme in both fixed and system modes', () => {
    const media = installMatchMediaMock(false);
    const { result } = renderHook(() => useTheme());

    expect(result.current.mode).toBe('system');
    expect(result.current.systemTheme).toBe('fog-light');

    act(() => {
      result.current.setLightTheme('mist-light');
      result.current.setTheme('carbon-dark');
    });
    expect(result.current.mode).toBe('fixed');
    expect(result.current.theme).toBe('carbon-dark');
    expect(result.current.systemTheme).toBe('mist-light');

    act(() => {
      media.dispatchChange(true);
    });
    expect(result.current.theme).toBe('carbon-dark');
    expect(result.current.systemTheme).toBe('carbon-dark');
  });

  it('seeds remembered light or dark variant from fixedTheme when variant storage keys are absent', () => {
    installMatchMediaMock(false);
    localStorage.setItem('strmflow_theme', 'mist-light');
    const lightHook = renderHook(() => useTheme());

    expect(lightHook.result.current.mode).toBe('fixed');
    expect(lightHook.result.current.lightTheme).toBe('mist-light');
    expect(lightHook.result.current.systemTheme).toBe('mist-light');

    act(() => {
      lightHook.result.current.setMode('system');
    });
    expect(lightHook.result.current.mode).toBe('system');
    expect(lightHook.result.current.theme).toBe('mist-light');
    expect(localStorage.getItem('strmflow_theme')).toBe('system');
    expect(localStorage.getItem('strmflow_theme_last_light')).toBe('mist-light');
    lightHook.unmount();

    const remountedLightHook = renderHook(() => useTheme());
    expect(remountedLightHook.result.current.mode).toBe('system');
    expect(remountedLightHook.result.current.lightTheme).toBe('mist-light');
    expect(remountedLightHook.result.current.theme).toBe('mist-light');
    remountedLightHook.unmount();

    localStorage.clear();
    installMatchMediaMock(true);
    localStorage.setItem('strmflow_theme', 'carbon-dark');
    const darkHook = renderHook(() => useTheme());

    expect(darkHook.result.current.mode).toBe('fixed');
    expect(darkHook.result.current.darkTheme).toBe('carbon-dark');
    expect(darkHook.result.current.systemTheme).toBe('carbon-dark');

    act(() => {
      darkHook.result.current.setMode('system');
    });
    expect(darkHook.result.current.mode).toBe('system');
    expect(darkHook.result.current.theme).toBe('carbon-dark');
    expect(localStorage.getItem('strmflow_theme')).toBe('system');
    expect(localStorage.getItem('strmflow_theme_last_dark')).toBe('carbon-dark');
    darkHook.unmount();

    const remountedDarkHook = renderHook(() => useTheme());
    expect(remountedDarkHook.result.current.mode).toBe('system');
    expect(remountedDarkHook.result.current.darkTheme).toBe('carbon-dark');
    expect(remountedDarkHook.result.current.theme).toBe('carbon-dark');
    remountedDarkHook.unmount();
  });

  it('tracks live OS theme changes via legacy addListener and cleans up via removeListener', () => {
    let matches = false;
    const listeners = new Set<(event: MediaQueryListEvent) => void>();
    const addListener = vi.fn((listener: (event: MediaQueryListEvent) => void) => {
      listeners.add(listener);
    });
    const removeListener = vi.fn((listener: (event: MediaQueryListEvent) => void) => {
      listeners.delete(listener);
    });

    Object.defineProperty(window, 'matchMedia', {
      configurable: true,
      writable: true,
      value: vi.fn().mockImplementation((query: string) => ({
        get matches() {
          return matches;
        },
        media: query,
        onchange: null,
        addListener,
        removeListener,
      })),
    });

    const { result, unmount } = renderHook(() => useTheme());
    expect(result.current.mode).toBe('system');
    expect(result.current.dark).toBe(false);
    expect(result.current.theme).toBe('fog-light');
    expect(addListener).toHaveBeenCalledTimes(1);

    act(() => {
      matches = true;
      const event = {
        matches: true,
        media: '(prefers-color-scheme: dark)',
      } as MediaQueryListEvent;
      for (const listener of listeners) {
        listener(event);
      }
    });
    expect(result.current.dark).toBe(true);
    expect(result.current.theme).toBe('soft-graphite');
    expect(result.current.systemTheme).toBe('soft-graphite');

    unmount();
    expect(removeListener).toHaveBeenCalledTimes(1);
    expect(listeners.size).toBe(0);
  });
});
