export type BrandIconId = 'swiss-cobalt' | 'monochrome-loop' | 'split-s' | 'kinetic-play';

export type BrandIconTheme = 'light' | 'dark';

export interface BrandIconPath {
  d: string;
  fill: string;
}

export interface BrandIconPalette {
  bg: string;
  border?: string;
  paths: readonly BrandIconPath[];
}

export interface BrandIconPreset {
  id: BrandIconId;
  name: string;
  code: string;
  summary: string;
  light: BrandIconPalette;
  dark: BrandIconPalette;
}

export const DEFAULT_BRAND_ICON: BrandIconId = 'swiss-cobalt';

export const BRAND_ICON_PRESETS: readonly BrandIconPreset[] = [
  {
    id: 'swiss-cobalt',
    name: '翡翠阶梯流',
    code: 'Swiss Emerald',
    summary: '',
    light: {
      bg: '#059669',
      paths: [
        { d: 'M15 15H41L35 24H15V15Z', fill: '#FFFFFF' },
        { d: 'M23 28H49L43 37H17L23 28Z', fill: '#FFFFFF' },
        { d: 'M15 41H36L30 50H15V41Z', fill: '#A7F3D0' },
      ],
    },
    dark: {
      bg: '#10B981',
      paths: [
        { d: 'M15 15H41L35 24H15V15Z', fill: '#FFFFFF' },
        { d: 'M23 28H49L43 37H17L23 28Z', fill: '#FFFFFF' },
        { d: 'M15 41H36L30 50H15V41Z', fill: '#D1FAE5' },
      ],
    },
  },
  {
    id: 'monochrome-loop',
    name: '几何双折环',
    code: 'Arch Loop',
    summary: '',
    light: {
      bg: '#F4F4F5',
      border: '#D4D4D8',
      paths: [
        { d: 'M25 14H48V24H34L25 33H16V23L25 14Z', fill: '#18181B' },
        { d: 'M39 50H16V40H30L39 31H48V41L39 50Z', fill: '#059669' },
      ],
    },
    dark: {
      bg: '#1C1E23',
      border: '#32363F',
      paths: [
        { d: 'M25 14H48V24H34L25 33H16V23L25 14Z', fill: '#F4F4F5' },
        { d: 'M39 50H16V40H30L39 31H48V41L39 50Z', fill: '#34D399' },
      ],
    },
  },
  {
    id: 'split-s',
    name: '负空间双折 S',
    code: 'Split-S',
    summary: '',
    light: {
      bg: '#ECFDF5',
      border: '#A7F3D0',
      paths: [
        {
          d: 'M48 12H27A11 11 0 0 0 27 34L31 26H27A3 3 0 0 1 27 20H43L48 12Z',
          fill: '#065F46',
        },
        {
          d: 'M16 52H37A11 11 0 0 0 37 30L33 38H37A3 3 0 0 1 37 44H21L16 52Z',
          fill: '#10B981',
        },
      ],
    },
    dark: {
      bg: '#0E241C',
      border: '#1E4A3A',
      paths: [
        {
          d: 'M48 12H27A11 11 0 0 0 27 34L31 26H27A3 3 0 0 1 27 20H43L48 12Z',
          fill: '#FFFFFF',
        },
        {
          d: 'M16 52H37A11 11 0 0 0 37 30L33 38H37A3 3 0 0 1 37 44H21L16 52Z',
          fill: '#34D399',
        },
      ],
    },
  },
  {
    id: 'kinetic-play',
    name: '切片流媒体三角',
    code: 'Kinetic Play',
    summary: '',
    light: {
      bg: '#F4F7F5',
      border: '#D1DFD8',
      paths: [
        { d: 'M16 14L32 23H16V14Z', fill: '#18181B' },
        { d: 'M21 27H42L50 32L42 37H21V27Z', fill: '#059669' },
        { d: 'M16 41H32L16 50V41Z', fill: '#18181B' },
      ],
    },
    dark: {
      bg: '#14171A',
      border: '#2B3137',
      paths: [
        { d: 'M16 14L32 23H16V14Z', fill: '#F4F4F5' },
        { d: 'M21 27H42L50 32L42 37H21V27Z', fill: '#34D399' },
        { d: 'M16 41H32L16 50V41Z', fill: '#F4F4F5' },
      ],
    },
  },
];

const PRESET_MAP: Record<BrandIconId, BrandIconPreset> = BRAND_ICON_PRESETS.reduce(
  (acc, item) => {
    acc[item.id] = item;
    return acc;
  },
  {} as Record<BrandIconId, BrandIconPreset>
);

export function normalizeBrandIcon(raw?: string | null): BrandIconId {
  const key = raw?.trim() as BrandIconId | undefined;
  if (key && Object.prototype.hasOwnProperty.call(PRESET_MAP, key)) {
    return key;
  }
  return DEFAULT_BRAND_ICON;
}

export function getBrandIconPreset(raw?: string | null): BrandIconPreset {
  return PRESET_MAP[normalizeBrandIcon(raw)];
}

export function buildBrandIconSvgString(
  raw?: string | null,
  theme: BrandIconTheme = 'light'
): string {
  const preset = getBrandIconPreset(raw);
  const palette = theme === 'dark' ? preset.dark : preset.light;
  const bgRect = palette.border
    ? `<rect x="1" y="1" width="62" height="62" rx="14" fill="${palette.bg}" stroke="${palette.border}" stroke-width="2"/>`
    : `<rect width="64" height="64" rx="15" fill="${palette.bg}"/>`;
  const pathsMarkup = palette.paths.map((p) => `<path d="${p.d}" fill="${p.fill}"/>`).join('');
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" fill="none">${bgRect}${pathsMarkup}</svg>`;
}

export function buildBrandIconDataUri(
  raw?: string | null,
  theme: BrandIconTheme = 'light'
): string {
  return `data:image/svg+xml,${encodeURIComponent(buildBrandIconSvgString(raw, theme))}`;
}
