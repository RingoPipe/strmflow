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
const { readFileSync } = (await import(/* @vite-ignore */ fsModuleName)) as {
  readFileSync: (path: string, encoding: 'utf8') => string;
};
const INDEX_CSS = readFileSync('src/index.css', 'utf8');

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

function parseRgbTriplet(value: string, tokenName: string, theme: ThemeName): RgbTuple {
  const parts = value.split(/\s+/).map(Number);
  if (parts.length !== 3 || parts.some((n) => !Number.isFinite(n))) {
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
});
