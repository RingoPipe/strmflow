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
  });

  it('normalizes valid presets and falls back to default for unknown values', () => {
    expect(BRAND_ICON_PRESETS).toHaveLength(4);
    expect(normalizeBrandIcon('kinetic-play')).toBe('kinetic-play');
    expect(normalizeBrandIcon(' swiss-cobalt ')).toBe('swiss-cobalt');
    expect(normalizeBrandIcon('monochrome-loop')).toBe('monochrome-loop');
    expect(normalizeBrandIcon('invalid-id')).toBe(DEFAULT_BRAND_ICON);
    expect(normalizeBrandIcon(undefined)).toBe(DEFAULT_BRAND_ICON);
    expect(getBrandIconPreset('unknown').id).toBe(DEFAULT_BRAND_ICON);
  });

  it('generates flat SVG markup and data URI without gradients', () => {
    const svg = buildBrandIconSvgString('swiss-cobalt');
    expect(svg).toContain('fill="#2563EB"');
    expect(svg).not.toContain('Gradient');
    const uri = buildBrandIconDataUri('swiss-cobalt');
    expect(uri.startsWith('data:image/svg+xml,')).toBe(true);
  });

  it('updates store, localStorage, BrandLogo SVG, and document favicon', () => {
    const { container, rerender } = render(<BrandLogo />);
    expect(container.querySelector('svg')?.getAttribute('data-brand-icon')).toBe('split-s');

    act(() => {
      setBrandIcon('monochrome-loop');
    });
    expect(getBrandIcon()).toBe('monochrome-loop');
    expect(localStorage.getItem(BRAND_ICON_STORAGE_KEY)).toBe('monochrome-loop');
    const fav = document.getElementById('strmflow-favicon-svg') as HTMLLinkElement | null;
    expect(fav?.href).toContain(encodeURIComponent('#111113'));

    rerender(<BrandLogo />);
    expect(container.querySelector('svg')?.getAttribute('data-brand-icon')).toBe('monochrome-loop');

    act(() => {
      setBrandIcon('kinetic-play', { persistLocal: false });
    });
    expect(getBrandIcon()).toBe('kinetic-play');
    expect(localStorage.getItem(BRAND_ICON_STORAGE_KEY)).toBe('monochrome-loop');

    rerender(<BrandLogo variant="swiss-cobalt" />);
    expect(container.querySelector('svg')?.getAttribute('data-brand-icon')).toBe('swiss-cobalt');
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
