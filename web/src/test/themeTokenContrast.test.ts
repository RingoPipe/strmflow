import { describe, expect, it } from 'vitest';
import {
  btnDangerSolidCls,
  btnGhostCls,
  btnSecondaryCls,
  inputCls,
  selectCls,
  selectInlineCls,
  textareaCls,
} from '../components/ui/styles';

type RgbTuple = [number, number, number];
type ThemeName = 'fog-light' | 'mist-light' | 'carbon-dark' | 'soft-graphite';

const fsModuleName = 'node:fs';
const pathModuleName = 'node:path';
const { existsSync, readFileSync } = (await import(/* @vite-ignore */ fsModuleName)) as {
  existsSync: (path: string) => boolean;
  readFileSync: (path: string, encoding: 'utf8') => string;
};
const { resolve } = (await import(/* @vite-ignore */ pathModuleName)) as {
  resolve: (...segments: string[]) => string;
};
const INDEX_CSS = readFileSync(resolve('src/index.css'), 'utf8');
const FONTS_CSS = readFileSync(resolve('src/styles/fonts.css'), 'utf8');

function parseHexColor(value: string | undefined, tokenName: string, theme: ThemeName): RgbTuple {
  if (typeof value !== 'string') {
    throw new Error(`Missing hex color token ${tokenName} in ${theme}`);
  }
  const normalized = value.trim();
  const match = normalized.match(/^#([0-9a-f]{6})$/i);
  if (!match) {
    throw new Error(`Expected 6-digit hex color for ${tokenName} in ${theme}, got "${value}"`);
  }
  const hex = match[1];
  return [
    Number.parseInt(hex.slice(0, 2), 16),
    Number.parseInt(hex.slice(2, 4), 16),
    Number.parseInt(hex.slice(4, 6), 16),
  ];
}

function extractThemeBlock(css: string, selectorPattern: RegExp): Record<string, string> {
  const match = css.match(selectorPattern);
  if (!match || !match[1]) {
    throw new Error(`Theme block not found for pattern: ${selectorPattern}`);
  }
  const tokens: Record<string, string> = {};
  const declRegex = /(--[a-z0-9-]+)\s*:\s*([^;]+);/gi;
  let decl: RegExpExecArray | null;
  while ((decl = declRegex.exec(match[1])) !== null) {
    tokens[decl[1]] = decl[2].trim();
  }
  return tokens;
}

function parseRgbTriplet(value: string | undefined, tokenName: string, theme: ThemeName): RgbTuple {
  if (typeof value !== 'string') {
    throw new Error(`Missing RGB triplet token ${tokenName} in ${theme}`);
  }
  const parts = value.trim().split(/\s+/).map(Number);
  if (parts.length !== 3 || parts.some((n) => !Number.isFinite(n) || n < 0 || n > 255)) {
    throw new Error(`Expected RGB triplet for ${tokenName} in ${theme}, got "${value}"`);
  }
  return [parts[0], parts[1], parts[2]];
}

function channelToLinear(channel: number): number {
  const srgb = channel / 255;
  return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
}

function relativeLuminance([r, g, b]: RgbTuple): number {
  return 0.2126 * channelToLinear(r) + 0.7152 * channelToLinear(g) + 0.0722 * channelToLinear(b);
}

function contrastRatio(fg: RgbTuple, bg: RgbTuple): number {
  const l1 = relativeLuminance(fg);
  const l2 = relativeLuminance(bg);
  const lighter = Math.max(l1, l2);
  const darker = Math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

function loadResolvedThemes(): Record<ThemeName, Record<string, string>> {
  const fogLight = extractThemeBlock(
    INDEX_CSS,
    /:root,\s*:root\[data-theme='fog-light'\]\s*\{([^}]*)\}/
  );
  const mistLight = extractThemeBlock(INDEX_CSS, /:root\[data-theme='mist-light'\]\s*\{([^}]*)\}/);
  const carbonDark = extractThemeBlock(
    INDEX_CSS,
    /\.dark,\s*\.dark\[data-theme='carbon-dark'\]\s*\{([^}]*)\}/
  );
  const softGraphite = extractThemeBlock(
    INDEX_CSS,
    /\.dark\[data-theme='soft-graphite'\]\s*\{([^}]*)\}/
  );

  return {
    'fog-light': { ...fogLight },
    'mist-light': { ...fogLight, ...mistLight },
    'carbon-dark': { ...fogLight, ...carbonDark },
    'soft-graphite': { ...fogLight, ...carbonDark, ...softGraphite },
  };
}

describe('Four-theme WCAG 2.2 SC 1.4.11 non-text contrast tokens', () => {
  const themes = loadResolvedThemes();
  const themeNames: ThemeName[] = ['fog-light', 'mist-light', 'carbon-dark', 'soft-graphite'];

  it.each(themeNames)(
    'meets >= 3:1 contrast for --control-border, --control-border-hover, and --control-track-off vs --surface-card and --surface-elevated in %s',
    (theme) => {
      const tokens = themes[theme];
      const surfaceCard = parseRgbTriplet(tokens['--surface-card'], '--surface-card', theme);
      const surfaceElevated = parseRgbTriplet(
        tokens['--surface-elevated'],
        '--surface-elevated',
        theme
      );
      const controlBorder = parseRgbTriplet(tokens['--control-border'], '--control-border', theme);
      const controlBorderHover = parseRgbTriplet(
        tokens['--control-border-hover'],
        '--control-border-hover',
        theme
      );
      const controlTrackOff = parseRgbTriplet(
        tokens['--control-track-off'],
        '--control-track-off',
        theme
      );

      expect(contrastRatio(controlBorder, surfaceCard)).toBeGreaterThanOrEqual(3.7);
      expect(contrastRatio(controlBorderHover, surfaceCard)).toBeGreaterThanOrEqual(6.5);
      expect(contrastRatio(controlBorder, surfaceElevated)).toBeGreaterThanOrEqual(3.0);
      expect(contrastRatio(controlTrackOff, surfaceElevated)).toBeGreaterThanOrEqual(3.0);
    }
  );

  it.each(themeNames)(
    'meets >= 3:1 contrast for --indicator-* fills vs --surface-subtle, --surface-card, and --surface-sidebar in %s',
    (theme) => {
      const tokens = themes[theme];
      const surfaceSubtle = parseRgbTriplet(tokens['--surface-subtle'], '--surface-subtle', theme);
      const surfaceCard = parseRgbTriplet(tokens['--surface-card'], '--surface-card', theme);
      const surfaceSidebar = parseRgbTriplet(
        tokens['--surface-sidebar'],
        '--surface-sidebar',
        theme
      );
      const surfaceWarning = parseRgbTriplet(
        tokens['--surface-warning'],
        '--surface-warning',
        theme
      );
      const isDark = theme === 'carbon-dark' || theme === 'soft-graphite';
      const minExpected = isDark ? 5.0 : 3.35;

      for (const tokenName of [
        '--indicator-good',
        '--indicator-warn',
        '--indicator-bad',
        '--indicator-neutral',
      ]) {
        const fill = parseRgbTriplet(tokens[tokenName], tokenName, theme);
        expect(contrastRatio(fill, surfaceSubtle)).toBeGreaterThanOrEqual(minExpected);
        expect(contrastRatio(fill, surfaceCard)).toBeGreaterThanOrEqual(minExpected);
        expect(contrastRatio(fill, surfaceSidebar)).toBeGreaterThanOrEqual(minExpected);
      }

      const warnFill = parseRgbTriplet(tokens['--indicator-warn'], '--indicator-warn', theme);
      expect(contrastRatio(warnFill, surfaceWarning)).toBeGreaterThanOrEqual(3.0);
    }
  );

  it('preserves low-glare decorative hairline borders across all four themes', () => {
    expect(themes['fog-light']['--border-default']).toBe('rgba(9, 9, 11, 0.09)');
    expect(themes['mist-light']['--border-default']).toBe('rgba(15, 28, 22, 0.095)');
    expect(themes['carbon-dark']['--border-default']).toBe('rgba(255, 255, 255, 0.105)');
    expect(themes['soft-graphite']['--border-default']).toBe('rgba(255, 255, 255, 0.115)');
  });

  it('routes all six shared interactive control and button classes to semantic control-border tokens', () => {
    const sharedClasses = [
      inputCls,
      textareaCls,
      selectCls,
      selectInlineCls,
      btnSecondaryCls,
      btnGhostCls,
    ];
    for (const cls of sharedClasses) {
      expect(cls).toContain('border-control-border');
      expect(cls).toContain('hover:border-control-border-hover');
      expect(cls).not.toContain('border-border-default');
      expect(cls).not.toContain('hover:border-border-strong');
    }
  });

  it.each(themeNames)(
    'meets WCAG 2.2 AA (>= 4.5:1) contrast for --surface-danger-solid and --surface-danger-solid-hover with white text in %s',
    (theme) => {
      const tokens = themes[theme];
      const white: RgbTuple = [255, 255, 255];
      const dangerSolid = parseRgbTriplet(
        tokens['--surface-danger-solid'],
        '--surface-danger-solid',
        theme
      );
      const dangerSolidHover = parseRgbTriplet(
        tokens['--surface-danger-solid-hover'],
        '--surface-danger-solid-hover',
        theme
      );

      expect(contrastRatio(white, dangerSolid)).toBeGreaterThanOrEqual(4.5);
      expect(contrastRatio(white, dangerSolidHover)).toBeGreaterThanOrEqual(4.5);
    }
  );

  it.each(themeNames)(
    'meets WCAG 2.2 AA (>= 4.5:1) contrast for semantic tooltip tokens and keeps dark tooltips lighter than --surface-elevated in %s',
    (theme) => {
      const tokens = themes[theme];
      const surfaceTooltip = parseRgbTriplet(
        tokens['--surface-tooltip'],
        '--surface-tooltip',
        theme
      );
      const inkTooltip = parseRgbTriplet(tokens['--ink-tooltip'], '--ink-tooltip', theme);
      expect(contrastRatio(inkTooltip, surfaceTooltip)).toBeGreaterThanOrEqual(4.5);
      expect(tokens['--border-tooltip']).toBeTruthy();

      if (theme === 'carbon-dark' || theme === 'soft-graphite') {
        const surfaceElevated = parseRgbTriplet(
          tokens['--surface-elevated'],
          '--surface-elevated',
          theme
        );
        expect(relativeLuminance(surfaceTooltip)).toBeGreaterThan(
          relativeLuminance(surfaceElevated)
        );
      }
    }
  );

  it('keeps btnDangerSolidCls pure-flat with semantic danger-solid tokens and zero drop shadows', () => {
    expect(btnDangerSolidCls).toContain('bg-surface-danger-solid');
    expect(btnDangerSolidCls).toContain('hover:bg-surface-danger-solid-hover');
    expect(btnDangerSolidCls).not.toMatch(/\bshadow-/);
  });

  it.each(themeNames)(
    'meets WCAG 2.2 AA (>= 4.5:1) text contrast for semantic ink tokens and primary buttons in %s',
    (theme) => {
      const tokens = themes[theme];
      const surfaceCanvas = parseRgbTriplet(tokens['--surface-canvas'], '--surface-canvas', theme);
      const surfaceCard = parseRgbTriplet(tokens['--surface-card'], '--surface-card', theme);
      const surfaceSidebar = parseRgbTriplet(
        tokens['--surface-sidebar'],
        '--surface-sidebar',
        theme
      );
      const surfaceSubtle = parseRgbTriplet(tokens['--surface-subtle'], '--surface-subtle', theme);
      const surfaceElevated = parseRgbTriplet(
        tokens['--surface-elevated'],
        '--surface-elevated',
        theme
      );

      for (const inkToken of ['--ink-primary', '--ink-secondary', '--ink-muted', '--ink-subtle']) {
        const ink = parseRgbTriplet(tokens[inkToken], inkToken, theme);
        for (const bg of [
          surfaceCanvas,
          surfaceCard,
          surfaceSidebar,
          surfaceSubtle,
          surfaceElevated,
        ]) {
          expect(contrastRatio(ink, bg)).toBeGreaterThanOrEqual(4.5);
        }
      }

      const statusPairs: Array<[string, string]> = [
        ['--ink-badge', '--surface-badge'],
        ['--ink-danger', '--surface-danger'],
        ['--ink-warning', '--surface-warning'],
        ['--ink-success', '--surface-success'],
        ['--ink-info', '--surface-info'],
        ['--ink-accent', '--surface-accent'],
      ];
      for (const [fgToken, bgToken] of statusPairs) {
        const fg = parseRgbTriplet(tokens[fgToken], fgToken, theme);
        const bg = parseRgbTriplet(tokens[bgToken], bgToken, theme);
        expect(contrastRatio(fg, bg)).toBeGreaterThanOrEqual(4.5);
      }

      const btnFg = parseHexColor(tokens['--btn-primary-fg'], '--btn-primary-fg', theme);
      const btnBg = parseHexColor(tokens['--btn-primary-bg'], '--btn-primary-bg', theme);
      const btnHover = parseHexColor(tokens['--btn-primary-hover'], '--btn-primary-hover', theme);
      expect(contrastRatio(btnFg, btnBg)).toBeGreaterThanOrEqual(4.5);
      expect(contrastRatio(btnFg, btnHover)).toBeGreaterThanOrEqual(4.5);

      const white: RgbTuple = [255, 255, 255];
      for (const solidToken of [
        '--surface-warning-solid',
        '--surface-success-solid',
        '--surface-info-solid',
      ]) {
        const solidBg = parseRgbTriplet(tokens[solidToken], solidToken, theme);
        expect(contrastRatio(white, solidBg)).toBeGreaterThanOrEqual(4.5);
      }
    }
  );

  it.each(themeNames)(
    'meets WCAG 2.2 SC 1.4.11 (>= 3:1) contrast for focus rings and workflow canvas edges/nodes in %s',
    (theme) => {
      const tokens = themes[theme];
      const surfaceCanvas = parseRgbTriplet(tokens['--surface-canvas'], '--surface-canvas', theme);
      const surfaceCard = parseRgbTriplet(tokens['--surface-card'], '--surface-card', theme);
      const surfaceElevated = parseRgbTriplet(
        tokens['--surface-elevated'],
        '--surface-elevated',
        theme
      );
      const focusRing = parseHexColor(tokens['--focus-ring-color'], '--focus-ring-color', theme);
      const focusRingDanger = parseRgbTriplet(
        tokens['--focus-ring-danger'],
        '--focus-ring-danger',
        theme
      );

      for (const bg of [surfaceCanvas, surfaceCard, surfaceElevated]) {
        expect(contrastRatio(focusRing, bg)).toBeGreaterThanOrEqual(3.0);
        expect(contrastRatio(focusRingDanger, bg)).toBeGreaterThanOrEqual(3.0);
      }

      const workflowBg = parseHexColor(
        tokens['--workflow-canvas-bg'],
        '--workflow-canvas-bg',
        theme
      );
      for (const edgeToken of [
        '--edge-default',
        '--edge-active',
        '--edge-true',
        '--edge-false',
        '--workflow-node-border',
        '--workflow-node-border-hover',
      ]) {
        const stroke = parseHexColor(tokens[edgeToken], edgeToken, theme);
        expect(contrastRatio(stroke, workflowBg)).toBeGreaterThanOrEqual(3.0);
      }
    }
  );
});

describe('Global accessibility & offline webfont stylesheet invariants', () => {
  it('defines :focus-visible, forced-colors, and prefers-reduced-motion rules in src/index.css', () => {
    expect(INDEX_CSS).toContain(':focus-visible');
    expect(INDEX_CSS).toContain('outline: 2px solid var(--focus-ring-color)');
    expect(INDEX_CSS).toContain('@media (forced-colors: active)');
    expect(INDEX_CSS).toContain('@media (prefers-reduced-motion: reduce)');
    expect(INDEX_CSS).toContain('animation-duration: 0.01ms !important');
    expect(INDEX_CSS).toContain('transition-duration: 0.01ms !important');
  });

  it('keeps src/styles/fonts.css 100% offline with existing assets, swap display, and disjoint Noto Sans SC unicode-range slices', () => {
    expect(FONTS_CSS).not.toMatch(/https?:\/\//i);

    const startMarkerIdx = FONTS_CSS.indexOf(
      '/* Noto Sans SC Variable (frequency-tiered unicode-range slices) */'
    );
    const endMarkerIdx = FONTS_CSS.indexOf('/* End Noto Sans SC Variable slices */');
    expect(startMarkerIdx).toBeGreaterThanOrEqual(0);
    expect(endMarkerIdx).toBeGreaterThan(startMarkerIdx);

    const fontUrls = Array.from(FONTS_CSS.matchAll(/url\('([^']+)'\)/g), (m) => m[1]);
    expect(fontUrls.length).toBeGreaterThanOrEqual(8);
    for (const relUrl of fontUrls) {
      const assetPath = resolve('src/styles', relUrl);
      expect(existsSync(assetPath)).toBe(true);
    }

    const faceBlocks = Array.from(FONTS_CSS.matchAll(/@font-face\s*\{([^}]*)\}/g), (m) => m[1]);
    expect(faceBlocks.length).toBeGreaterThanOrEqual(9);
    const seenCjkCodepoints = new Set<number>();
    let cjkSliceCount = 0;
    let sawInterFallback = false;

    for (const block of faceBlocks) {
      expect(block).toMatch(/font-family:\s*'[^']+';/);
      expect(block).toMatch(/src:\s*[^;]+;/);
      expect(block).toMatch(/font-display:\s*swap;/);
      expect(block).toMatch(/font-style:\s*normal;/);
      expect(block).toMatch(/font-weight:\s*\d+\s+\d+;/);

      if (block.includes("font-family: 'Inter Fallback'")) {
        sawInterFallback = true;
        expect(block).toMatch(/ascent-override:\s*[0-9.]+%;/);
        expect(block).toMatch(/descent-override:\s*[0-9.]+%;/);
        expect(block).toMatch(/line-gap-override:\s*[0-9.]+%;/);
        expect(block).toMatch(/size-adjust:\s*[0-9.]+%;/);
      }

      if (!block.includes("font-family: 'Noto Sans SC Variable'")) continue;
      cjkSliceCount += 1;
      const rangeMatch = block.match(/unicode-range:\s*([^;]+);/s);
      expect(rangeMatch?.[1]).toBeTruthy();
      const parts = rangeMatch![1]
        .split(',')
        .map((p) => p.trim())
        .filter(Boolean);
      for (const part of parts) {
        const range = part.match(/^U\+([0-9A-Fa-f]+)(?:-([0-9A-Fa-f]+))?$/);
        expect(range).not.toBeNull();
        const start = Number.parseInt(range![1], 16);
        const end = range![2] ? Number.parseInt(range![2], 16) : start;
        expect(start).toBeLessThanOrEqual(end);
        expect(end).toBeLessThanOrEqual(0x10ffff);
        for (let cp = start; cp <= end; cp += 1) {
          expect(seenCjkCodepoints.has(cp)).toBe(false);
          seenCjkCodepoints.add(cp);
        }
      }
    }

    expect(sawInterFallback).toBe(true);
    expect(cjkSliceCount).toBe(6);
    expect(seenCjkCodepoints.size).toBeGreaterThan(3000);
  });
});
