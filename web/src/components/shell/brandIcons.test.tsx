import { describe, expect, it, beforeEach } from 'vitest';
import { act, render } from '@testing-library/react';
import {
  BRAND_ICON_PRESETS,
  DEFAULT_BRAND_ICON,
  buildBrandIconDataUri,
  buildBrandIconSvgString,
  getBrandIconPreset,
  normalizeBrandIcon,
} from './brandIcons';
import { BrandLogo } from './BrandLogo';
import {
  BRAND_ICON_STORAGE_KEY,
  getBrandIcon,
  resetBrandIconStoreForTest,
  setBrandIcon,
  syncDocumentFavicon,
} from '../../stores/brandIconStore';
import {
  getPageSubTitle,
  resetPageSubTitleForTest,
  setPageSubTitle,
  useSubPageTitle,
} from '../../stores/pageTitleStore';

function SubTitleProbe({ label }: { label?: string | null }) {
  useSubPageTitle(label);
  return null;
}

describe('brandIcons and brandIconStore', () => {
  beforeEach(() => {
    resetBrandIconStoreForTest();
    document.head.innerHTML = '';
    document.documentElement.classList.remove('dark');
  });

  it('normalizes valid presets and defaults to swiss-cobalt for unknown values', () => {
    expect(BRAND_ICON_PRESETS).toHaveLength(4);
    expect(DEFAULT_BRAND_ICON).toBe('swiss-cobalt');
    expect(BRAND_ICON_PRESETS[0].id).toBe('swiss-cobalt');
    expect(BRAND_ICON_PRESETS[1].id).toBe('monochrome-loop');
    expect(normalizeBrandIcon('kinetic-play')).toBe('kinetic-play');
    expect(normalizeBrandIcon(' split-s ')).toBe('split-s');
    expect(normalizeBrandIcon('monochrome-loop')).toBe('monochrome-loop');
    expect(normalizeBrandIcon('invalid-id')).toBe(DEFAULT_BRAND_ICON);
    expect(normalizeBrandIcon(undefined)).toBe(DEFAULT_BRAND_ICON);
    expect(getBrandIconPreset('unknown').id).toBe(DEFAULT_BRAND_ICON);
  });

  it('generates distinct light and dark flat SVG palettes without gradients', () => {
    const lightLoop = buildBrandIconSvgString('monochrome-loop', 'light');
    const darkLoop = buildBrandIconSvgString('monochrome-loop', 'dark');
    expect(lightLoop).toContain('fill="#F1F5F9"');
    expect(lightLoop).toContain('stroke="#CBD5E1"');
    expect(darkLoop).toContain('fill="#1E293B"');
    expect(darkLoop).toContain('fill="#F8FAFC"');
    expect(lightLoop).not.toContain('Gradient');

    const lightCobalt = buildBrandIconSvgString('swiss-cobalt', 'light');
    const darkCobalt = buildBrandIconSvgString('swiss-cobalt', 'dark');
    expect(lightCobalt).toContain('fill="#2563EB"');
    expect(darkCobalt).toContain('fill="#3B82F6"');

    const uri = buildBrandIconDataUri('swiss-cobalt', 'dark');
    expect(uri.startsWith('data:image/svg+xml,')).toBe(true);
  });

  it('updates store, localStorage, adaptive BrandLogo SVG, and theme-aware favicon', () => {
    const { container, rerender } = render(<BrandLogo />);
    expect(container.querySelector('svg')?.getAttribute('data-brand-icon')).toBe('swiss-cobalt');
    expect(container.querySelectorAll('svg > g')).toHaveLength(2);

    act(() => {
      setBrandIcon('monochrome-loop');
    });
    expect(getBrandIcon()).toBe('monochrome-loop');
    expect(localStorage.getItem(BRAND_ICON_STORAGE_KEY)).toBe('monochrome-loop');
    const fav = document.getElementById('strmflow-favicon-svg') as HTMLLinkElement | null;
    expect(fav?.href).toContain(encodeURIComponent('#F1F5F9'));

    syncDocumentFavicon('monochrome-loop', true);
    expect(fav?.href).toContain(encodeURIComponent('#1E293B'));

    document.documentElement.classList.add('dark');
    act(() => {
      setBrandIcon('kinetic-play', { persistLocal: false });
    });
    expect(getBrandIcon()).toBe('kinetic-play');
    expect(localStorage.getItem(BRAND_ICON_STORAGE_KEY)).toBe('monochrome-loop');
    expect(fav?.href).toContain(encodeURIComponent('#0F172A'));

    rerender(<BrandLogo variant="split-s" />);
    expect(container.querySelector('svg')?.getAttribute('data-brand-icon')).toBe('split-s');
  });
});

describe('pageTitleStore', () => {
  beforeEach(() => {
    resetPageSubTitleForTest();
  });

  it('syncs and cleans up sub-page title via useSubPageTitle', () => {
    setPageSubTitle('  媒体增删明细  ');
    expect(getPageSubTitle()).toBe('媒体增删明细');
    setPageSubTitle('媒体增删明细');
    expect(getPageSubTitle()).toBe('媒体增删明细');

    const { rerender, unmount } = render(<SubTitleProbe label="Telegram" />);
    expect(getPageSubTitle()).toBe('Telegram');
    rerender(<SubTitleProbe label="企业微信" />);
    expect(getPageSubTitle()).toBe('企业微信');
    unmount();
    expect(getPageSubTitle()).toBeNull();
  });
});
