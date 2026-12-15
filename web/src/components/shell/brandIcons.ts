export type BrandIconId = 'split-s' | 'kinetic-play' | 'swiss-cobalt' | 'monochrome-loop';

export interface BrandIconPath {
  d: string;
  fill: string;
}

export interface BrandIconPreset {
  id: BrandIconId;
  name: string;
  code: string;
  summary: string;
  bg: string;
  paths: readonly BrandIconPath[];
}

export const DEFAULT_BRAND_ICON: BrandIconId = 'split-s';

export const BRAND_ICON_PRESETS: readonly BrandIconPreset[] = [
  {
    id: 'split-s',
    name: '负空间双折 S',
    code: 'Split-S',
    summary: '深碳底配对称双流折带，品牌辨识度最高',
    bg: '#111318',
    paths: [
      {
        d: 'M48 12H27A11 11 0 0 0 27 34L31 26H27A3 3 0 0 1 27 20H43L48 12Z',
        fill: '#FFFFFF',
      },
      {
        d: 'M16 52H37A11 11 0 0 0 37 30L33 38H37A3 3 0 0 1 37 44H21L16 52Z',
        fill: '#3B82F6',
      },
    ],
  },
  {
    id: 'kinetic-play',
    name: '切片流媒体三角',
    code: 'Kinetic Play',
    summary: '三段前推播放轮廓，16px 标签页边缘锐利',
    bg: '#0F1115',
    paths: [
      { d: 'M16 14L32 23H16V14Z', fill: '#FFFFFF' },
      { d: 'M21 27H42L50 32L42 37H21V27Z', fill: '#3B82F6' },
      { d: 'M16 41H32L16 50V41Z', fill: '#FFFFFF' },
    ],
  },
  {
    id: 'swiss-cobalt',
    name: '瑞士蓝阶梯流',
    code: 'Swiss Cobalt',
    summary: '纯平钴蓝底配白切角阶梯，多标签页更醒目',
    bg: '#2563EB',
    paths: [
      { d: 'M15 15H41L35 24H15V15Z', fill: '#FFFFFF' },
      { d: 'M23 28H49L43 37H17L23 28Z', fill: '#FFFFFF' },
      { d: 'M15 41H36L30 50H15V41Z', fill: '#BFDBFE' },
    ],
  },
  {
    id: 'monochrome-loop',
    name: '纯黑白建筑环',
    code: 'Monochrome',
    summary: '极简无彩色黑白双折通道，克制工程质感',
    bg: '#111113',
    paths: [
      { d: 'M25 14H48V24H34L25 33H16V23L25 14Z', fill: '#FFFFFF' },
      { d: 'M39 50H16V40H30L39 31H48V41L39 50Z', fill: '#A1A1AA' },
    ],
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

export function buildBrandIconSvgString(raw?: string | null): string {
  const preset = getBrandIconPreset(raw);
  const pathsMarkup = preset.paths.map((p) => `<path d="${p.d}" fill="${p.fill}"/>`).join('');
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" fill="none"><rect width="64" height="64" rx="15" fill="${preset.bg}"/>${pathsMarkup}</svg>`;
}

export function buildBrandIconDataUri(raw?: string | null): string {
  return `data:image/svg+xml,${encodeURIComponent(buildBrandIconSvgString(raw))}`;
}
