import { flushSync } from 'react-dom';
import { getBrandIcon, syncDocumentFavicon } from '../../stores/brandIconStore';
import {
  getThemePreset,
  isDarkTheme,
  type ThemeId,
  type ThemeMode,
  type ThemePreference,
} from './presets';
import {
  REDUCED_MOTION_MEDIA_QUERY,
  matchesMediaQuery,
  readRememberedDarkVariant,
  readRememberedLightVariant,
  writeStoredTheme,
} from './storage';

export const THEME_SYNC_EVENT = 'strmflow:theme-change';

let activeSyncPreference: ThemePreference | null = null;

type DocumentWithViewTransition = Document & {
  startViewTransition?: (updateCallback: () => void) => { finished?: Promise<unknown> } | void;
};

export function getActiveSyncPreference(): ThemePreference | null {
  return activeSyncPreference;
}

export function applyThemeToDocument(theme: ThemeId, mode: ThemeMode = 'fixed'): void {
  if (typeof document === 'undefined' || !document.documentElement) return;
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

export function runWithViewTransition(commit: () => void): void {
  const doc = typeof document !== 'undefined' ? (document as DocumentWithViewTransition) : null;
  if (
    doc &&
    typeof doc.startViewTransition === 'function' &&
    !matchesMediaQuery(REDUCED_MOTION_MEDIA_QUERY)
  ) {
    let committed = false;
    try {
      const transition = doc.startViewTransition(() => {
        committed = true;
        flushSync(commit);
      });
      if (transition && typeof transition === 'object' && transition.finished) {
        void transition.finished.catch(() => {});
      }
      return;
    } catch {
      if (committed) {
        return;
      }
      // Fall through to synchronous update when View Transitions API throws before invoking commit
    }
  }
  commit();
}

export function dispatchThemeSync(nextPref: ThemePreference, resolvedTheme: ThemeId): void {
  if (typeof window === 'undefined') {
    return;
  }
  const prevSyncPreference = activeSyncPreference;
  activeSyncPreference = nextPref;
  try {
    window.dispatchEvent(new CustomEvent<ThemeId>(THEME_SYNC_EVENT, { detail: resolvedTheme }));
  } finally {
    activeSyncPreference = prevSyncPreference;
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
