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

const fsModuleName = 'node:fs';
const { readFileSync } = (await import(/* @vite-ignore */ fsModuleName)) as {
  readFileSync: (path: string, encoding: 'utf8') => string;
};
const INDEX_HTML = readFileSync('index.html', 'utf8');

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
    expect(lightLoop).toContain('fill="#F4F4F5"');
    expect(lightLoop).toContain('stroke="#D4D4D8"');
    expect(darkLoop).toContain('fill="#1C1E23"');
    expect(darkLoop).toContain('fill="#F4F4F5"');
    expect(lightLoop).not.toContain('Gradient');

    const lightCobalt = buildBrandIconSvgString('swiss-cobalt', 'light');
    const darkCobalt = buildBrandIconSvgString('swiss-cobalt', 'dark');
    expect(lightCobalt).toContain('fill="#059669"');
    expect(darkCobalt).toContain('fill="#10B981"');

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
    expect(fav?.href).toContain(encodeURIComponent('#F4F4F5'));

    syncDocumentFavicon('monochrome-loop', true);
    expect(fav?.href).toContain(encodeURIComponent('#1C1E23'));

    document.documentElement.classList.add('dark');
    act(() => {
      setBrandIcon('kinetic-play', { persistLocal: false });
    });
    expect(getBrandIcon()).toBe('kinetic-play');
    expect(localStorage.getItem(BRAND_ICON_STORAGE_KEY)).toBe('monochrome-loop');
    expect(fav?.href).toContain(encodeURIComponent('#14171A'));

    rerender(<BrandLogo variant="split-s" />);
    expect(container.querySelector('svg')?.getAttribute('data-brand-icon')).toBe('split-s');
  });

  it('keeps web/index.html inline iconMap SVGs in sync with BRAND_ICON_PRESETS for light and dark themes', () => {
    const iconMapMatch = INDEX_HTML.match(/var iconMap = \{([\s\S]*?)\};/);
    expect(iconMapMatch).not.toBeNull();
    const iconMapBlock = iconMapMatch?.[1] ?? '';

    for (const preset of BRAND_ICON_PRESETS) {
      const entryRegex = new RegExp(
        `'${preset.id}'\\s*:\\s*isDark\\s*\\?\\s*'(<svg[^>]*>[\\s\\S]*?<\\/svg>)'\\s*:\\s*'(<svg[^>]*>[\\s\\S]*?<\\/svg>)'`
      );
      const entryMatch = iconMapBlock.match(entryRegex);
      expect(entryMatch, `Missing iconMap entry for ${preset.id} in web/index.html`).not.toBeNull();
      expect(entryMatch?.[1]).toBe(buildBrandIconSvgString(preset.id, 'dark'));
      expect(entryMatch?.[2]).toBe(buildBrandIconSvgString(preset.id, 'light'));
    }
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

  it('only clears activeSubTitle on unmount when the unmounting hook still owns it', () => {
    const first = render(<SubTitleProbe label="网盘列表" />);
    expect(getPageSubTitle()).toBe('网盘列表');

    const second = render(<SubTitleProbe label="Rclone 挂载" />);
    expect(getPageSubTitle()).toBe('Rclone 挂载');

    first.unmount();
    expect(getPageSubTitle()).toBe('Rclone 挂载');

    const third = render(<SubTitleProbe label="Rclone 挂载" />);
    second.unmount();
    expect(getPageSubTitle()).toBe('Rclone 挂载');

    third.unmount();
    expect(getPageSubTitle()).toBeNull();
  });

  it('does not clear an externally updated subtitle when an older hook unmounts', () => {
    const probe = render(<SubTitleProbe label="账号管理" />);
    expect(getPageSubTitle()).toBe('账号管理');

    setPageSubTitle('外部详情页');
    probe.unmount();
    expect(getPageSubTitle()).toBe('外部详情页');
  });
});
