import { useSyncExternalStore } from 'react';
import {
  buildBrandIconDataUri,
  DEFAULT_BRAND_ICON,
  normalizeBrandIcon,
  type BrandIconId,
  type BrandIconTheme,
} from '../components/shell/brandIcons';

export const BRAND_ICON_STORAGE_KEY = 'strmflow_brand_icon';

type Listener = () => void;

const listeners = new Set<Listener>();

function readStoredBrandIcon(): BrandIconId {
  try {
    return normalizeBrandIcon(localStorage.getItem(BRAND_ICON_STORAGE_KEY));
  } catch {
    return DEFAULT_BRAND_ICON;
  }
}

function resolveActiveTheme(isDark?: boolean): BrandIconTheme {
  if (typeof isDark === 'boolean') {
    return isDark ? 'dark' : 'light';
  }
  if (typeof document !== 'undefined' && document.documentElement?.classList.contains('dark')) {
    return 'dark';
  }
  return 'light';
}

let currentBrandIcon: BrandIconId = readStoredBrandIcon();

export function syncDocumentFavicon(id: BrandIconId, isDark?: boolean): void {
  if (typeof document === 'undefined' || !document.head) return;
  const href = buildBrandIconDataUri(id, resolveActiveTheme(isDark));
  const existingById = document.getElementById('strmflow-favicon-svg');
  let link = existingById?.tagName === 'LINK' ? (existingById as HTMLLinkElement) : null;
  if (!link) {
    link = document.querySelector<HTMLLinkElement>('link[rel="icon"][type="image/svg+xml"]');
    if (link) {
      link.id = 'strmflow-favicon-svg';
    }
  }
  if (!link) {
    link = document.createElement('link');
    link.id = 'strmflow-favicon-svg';
    link.rel = 'icon';
    link.type = 'image/svg+xml';
    link.setAttribute('sizes', 'any');
    document.head.appendChild(link);
  }
  link.href = href;
  document
    .querySelectorAll<HTMLLinkElement>(
      'link[rel="icon"]:not(#strmflow-favicon-svg), link[rel="shortcut icon"]'
    )
    .forEach((stale) => stale.remove());
}

export function getBrandIcon(): BrandIconId {
  return currentBrandIcon;
}

export function setBrandIcon(raw?: string | null, opts?: { persistLocal?: boolean }): BrandIconId {
  const next = normalizeBrandIcon(raw);
  if (opts?.persistLocal !== false) {
    try {
      localStorage.setItem(BRAND_ICON_STORAGE_KEY, next);
    } catch {
      // Ignore storage quota or private-mode access errors.
    }
  }
  syncDocumentFavicon(next);
  if (next !== currentBrandIcon) {
    currentBrandIcon = next;
    for (const fn of Array.from(listeners)) {
      fn();
    }
  }
  return next;
}

export function resetBrandIconStoreForTest(): void {
  currentBrandIcon = DEFAULT_BRAND_ICON;
  try {
    localStorage.removeItem(BRAND_ICON_STORAGE_KEY);
  } catch {
    // Ignore storage access errors in test cleanup.
  }
  for (const fn of Array.from(listeners)) {
    fn();
  }
}

function subscribeBrandIcon(listener: Listener): () => void {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useBrandIcon(): BrandIconId {
  return useSyncExternalStore(subscribeBrandIcon, getBrandIcon, getBrandIcon);
}
