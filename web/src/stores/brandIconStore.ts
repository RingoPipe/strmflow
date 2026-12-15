import { useSyncExternalStore } from 'react';
import {
  buildBrandIconDataUri,
  DEFAULT_BRAND_ICON,
  normalizeBrandIcon,
  type BrandIconId,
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

let currentBrandIcon: BrandIconId = readStoredBrandIcon();

export function syncDocumentFavicon(id: BrandIconId): void {
  if (typeof document === 'undefined' || !document.head) return;
  const href = buildBrandIconDataUri(id);
  let link = document.getElementById('strmflow-favicon-svg') as HTMLLinkElement | null;
  if (!link) {
    link = document.querySelector<HTMLLinkElement>('link[rel="icon"][type="image/svg+xml"]');
  }
  if (!link) {
    link = document.createElement('link');
    link.id = 'strmflow-favicon-svg';
    link.rel = 'icon';
    link.type = 'image/svg+xml';
    document.head.appendChild(link);
  }
  link.href = href;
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
    listeners.forEach((fn) => fn());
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
  listeners.forEach((fn) => fn());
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
