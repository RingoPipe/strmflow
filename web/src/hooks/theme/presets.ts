export type LightThemeId = 'fog-light' | 'mist-light';
export type DarkThemeId = 'carbon-dark' | 'soft-graphite';
export type ThemeId = LightThemeId | DarkThemeId;
export type ThemeMode = 'system' | 'fixed';

export interface ThemePresetMeta {
  id: ThemeId;
  name: string;
  desc: string;
  isDark: boolean;
  themeColor: string;
  swatches: {
    bg: string;
    rail: string;
    card: string;
    accent: string;
  };
}

export interface ThemePreference {
  mode: ThemeMode;
  fixedTheme: ThemeId | null;
  lightTheme: LightThemeId;
  darkTheme: DarkThemeId;
}

export const THEME_PRESETS: readonly ThemePresetMeta[] = [
  {
    id: 'fog-light',
    name: '浅灰白',
    desc: '纯中性浅灰阶梯，清爽利落',
    isDark: false,
    themeColor: '#fafafa',
    swatches: { bg: '#fafafa', rail: '#f4f4f5', card: '#ffffff', accent: '#171719' },
  },
  {
    id: 'mist-light',
    name: '柔雾白',
    desc: '清透矿石雾白，轻盈舒缓',
    isDark: false,
    themeColor: '#f7faf8',
    swatches: { bg: '#f7faf8', rail: '#f0f4f2', card: '#ffffff', accent: '#141816' },
  },
  {
    id: 'carbon-dark',
    name: '深邃炭',
    desc: '中性深黑曜，高对比低眩光',
    isDark: true,
    themeColor: '#0f1013',
    swatches: { bg: '#0f1013', rail: '#141519', card: '#1a1b20', accent: '#ebecf0' },
  },
  {
    id: 'soft-graphite',
    name: '石墨暗',
    desc: '低疲劳中性石墨灰，长时护眼',
    isDark: true,
    themeColor: '#131417',
    swatches: { bg: '#131417', rail: '#17181c', card: '#1c1e23', accent: '#eaedf2' },
  },
];

export const LIGHT_THEME_PRESETS: readonly ThemePresetMeta[] = THEME_PRESETS.filter(
  (preset) => !preset.isDark
);

export const DARK_THEME_PRESETS: readonly ThemePresetMeta[] = THEME_PRESETS.filter(
  (preset) => preset.isDark
);

export function getThemePreset(id: ThemeId): ThemePresetMeta {
  return THEME_PRESETS.find((item) => item.id === id) ?? THEME_PRESETS[0];
}

export function isDarkTheme(id: ThemeId): id is DarkThemeId {
  return id === 'carbon-dark' || id === 'soft-graphite';
}
