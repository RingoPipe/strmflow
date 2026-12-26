import { act, renderHook } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { DEFAULT_BRAND_ICON } from '../components/shell/brandIcons';
import {
  BRAND_ICON_STORAGE_KEY,
  getBrandIcon,
  resetBrandIconStoreForTest,
  setBrandIcon,
  syncDocumentFavicon,
  useBrandIcon,
} from './brandIconStore';

describe('brandIconStore', () => {
  beforeEach(() => {
    document.head.innerHTML = '';
    document.documentElement.classList.remove('dark');
    resetBrandIconStoreForTest();
  });

  afterEach(() => {
    document.head.innerHTML = '';
    document.documentElement.classList.remove('dark');
    resetBrandIconStoreForTest();
  });

  it('updates subscribers via useBrandIcon, persists to localStorage, and honors persistLocal: false', () => {
    let renders = 0;
    const { result } = renderHook(() => {
      renders += 1;
      return useBrandIcon();
    });

    expect(result.current).toBe(DEFAULT_BRAND_ICON);
    expect(getBrandIcon()).toBe(DEFAULT_BRAND_ICON);
    const initialRenders = renders;

    act(() => {
      const applied = setBrandIcon('monochrome-loop');
      expect(applied).toBe('monochrome-loop');
    });
    expect(result.current).toBe('monochrome-loop');
    expect(localStorage.getItem(BRAND_ICON_STORAGE_KEY)).toBe('monochrome-loop');
    expect(renders).toBe(initialRenders + 1);

    // Setting the same icon again should not trigger extra renders
    act(() => {
      setBrandIcon('monochrome-loop');
    });
    expect(renders).toBe(initialRenders + 1);

    // persistLocal: false updates memory and favicon without overwriting localStorage
    act(() => {
      setBrandIcon('split-s', { persistLocal: false });
    });
    expect(result.current).toBe('split-s');
    expect(localStorage.getItem(BRAND_ICON_STORAGE_KEY)).toBe('monochrome-loop');

    // Unknown/invalid value falls back to DEFAULT_BRAND_ICON
    act(() => {
      const normalized = setBrandIcon('non-existent-icon');
      expect(normalized).toBe(DEFAULT_BRAND_ICON);
    });
    expect(result.current).toBe(DEFAULT_BRAND_ICON);
  });

  it('creates, updates, and deduplicates favicon link elements for light and dark themes', () => {
    const staleIcon = document.createElement('link');
    staleIcon.rel = 'icon';
    staleIcon.href = '/legacy.ico';
    const staleShortcut = document.createElement('link');
    staleShortcut.rel = 'shortcut icon';
    staleShortcut.href = '/shortcut.ico';
    document.head.append(staleIcon, staleShortcut);

    syncDocumentFavicon(DEFAULT_BRAND_ICON, false);

    const created = document.getElementById('strmflow-favicon-svg') as HTMLLinkElement | null;
    expect(created).not.toBeNull();
    expect(created?.rel).toBe('icon');
    expect(created?.type).toBe('image/svg+xml');
    expect(created?.getAttribute('sizes')).toBe('any');
    expect(created?.href).toContain('data:image/svg+xml');
    expect(document.querySelectorAll('link[rel="icon"], link[rel="shortcut icon"]')).toHaveLength(
      1
    );

    const lightHref = created?.href;

    // Explicit isDark=true produces dark favicon variant
    syncDocumentFavicon(DEFAULT_BRAND_ICON, true);
    expect(created?.href).not.toBe(lightHref);

    // Implicit theme resolution reads html.dark class
    document.documentElement.classList.add('dark');
    syncDocumentFavicon(DEFAULT_BRAND_ICON);
    const darkFromDomHref = created?.href;
    expect(darkFromDomHref).not.toBe(lightHref);

    // Reuses an existing svg icon link when #strmflow-favicon-svg is absent and keeps it connected
    document.head.innerHTML = '';
    const existingSvgLink = document.createElement('link');
    existingSvgLink.rel = 'icon';
    existingSvgLink.type = 'image/svg+xml';
    const extraStaleIcon = document.createElement('link');
    extraStaleIcon.rel = 'icon';
    extraStaleIcon.href = '/other.ico';
    document.head.append(existingSvgLink, extraStaleIcon);

    syncDocumentFavicon('monochrome-loop', false);
    expect(existingSvgLink.id).toBe('strmflow-favicon-svg');
    expect(existingSvgLink.isConnected).toBe(true);
    expect(existingSvgLink.href).toContain('data:image/svg+xml');
    expect(extraStaleIcon.isConnected).toBe(false);
    expect(document.querySelectorAll('link[rel="icon"]')).toHaveLength(1);
  });

  it('tolerates localStorage failures during setBrandIcon and resetBrandIconStoreForTest', () => {
    const setItemSpy = vi.spyOn(localStorage, 'setItem').mockImplementation(() => {
      throw new Error('QuotaExceededError');
    });
    const removeItemSpy = vi.spyOn(localStorage, 'removeItem').mockImplementation(() => {
      throw new Error('SecurityError');
    });

    try {
      expect(() => setBrandIcon('monochrome-loop')).not.toThrow();
      expect(setItemSpy).toHaveBeenCalledWith(BRAND_ICON_STORAGE_KEY, 'monochrome-loop');
      expect(getBrandIcon()).toBe('monochrome-loop');

      expect(() => resetBrandIconStoreForTest()).not.toThrow();
      expect(removeItemSpy).toHaveBeenCalledWith(BRAND_ICON_STORAGE_KEY);
      expect(getBrandIcon()).toBe(DEFAULT_BRAND_ICON);
    } finally {
      setItemSpy.mockRestore();
      removeItemSpy.mockRestore();
    }
  });
});
