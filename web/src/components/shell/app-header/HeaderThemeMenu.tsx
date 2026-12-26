import { memo } from 'react';
import { Check, Monitor, Palette } from 'lucide-react';
import {
  THEME_PRESETS,
  getThemePreset,
  type ThemeId,
  type ThemeMode,
} from '../../../hooks/useTheme';
import {
  PopoverMenu,
  PopoverMenuRadioGroup,
  PopoverMenuRadioItem,
  PopoverMenuSeparator,
} from '../../ui/PopoverMenu';

export interface HeaderThemeMenuProps {
  dark: boolean;
  theme?: ThemeId;
  themeMode?: ThemeMode;
  systemTheme?: ThemeId;
  onSelectTheme: (theme: ThemeId) => void;
  onSelectSystemTheme?: () => void;
}

export const HeaderThemeMenu = memo(function HeaderThemeMenu({
  dark,
  theme,
  themeMode,
  systemTheme,
  onSelectTheme,
  onSelectSystemTheme,
}: HeaderThemeMenuProps) {
  const activeTheme: ThemeId = theme ?? (dark ? 'soft-graphite' : 'fog-light');
  const activePreset = getThemePreset(activeTheme);
  const isSystemMode = themeMode === 'system';
  const systemPresetName = systemTheme
    ? getThemePreset(systemTheme).name
    : isSystemMode
      ? activePreset.name
      : null;
  const menuValue = isSystemMode && onSelectSystemTheme ? 'system' : activeTheme;

  return (
    <PopoverMenu
      ariaLabel="界面主题配色"
      align="end"
      sideOffset={6}
      className="w-52 max-w-[calc(100vw-1.5rem)] rounded-xl border border-border-default surface-elevated p-1.5 shadow-popover"
      trigger={
        <button
          type="button"
          className="inline-flex items-center justify-center gap-1.5 min-h-[38px] min-w-[38px] sm:min-h-[44px] sm:min-w-[44px] lg:min-h-0 lg:min-w-0 lg:h-8 rounded-lg border border-border-default bg-surface-card hover:bg-surface-subtle hover:border-border-strong px-2 sm:px-2.5 text-xs leading-none font-medium text-ink-secondary hover:text-ink-primary active:scale-[0.97] transition-[color,background-color,border-color,transform] duration-150"
        >
          {isSystemMode ? (
            <Monitor className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
          ) : (
            <Palette className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
          )}
          <span className="sr-only sm:not-sr-only">
            {isSystemMode ? `自动 · ${activePreset.name}` : activePreset.name}
          </span>
          <span className="sr-only">，选择主题配色</span>
        </button>
      }
    >
      <PopoverMenuRadioGroup
        value={menuValue}
        onValueChange={(next) => {
          if (next === 'system') {
            onSelectSystemTheme?.();
            return;
          }
          const matchedPreset = THEME_PRESETS.find((preset) => preset.id === next);
          if (matchedPreset) {
            onSelectTheme(matchedPreset.id);
          }
        }}
      >
        {onSelectSystemTheme && (
          <>
            <PopoverMenuRadioItem
              value="system"
              className={`w-full flex items-center justify-between gap-2 rounded-lg px-2.5 min-h-[40px] lg:min-h-0 py-2 text-left text-xs focus:outline-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--focus-ring-color)] cursor-pointer transition-colors duration-100 data-[highlighted]:bg-surface-subtle data-[highlighted]:text-ink-primary ${
                isSystemMode
                  ? 'bg-surface-subtle text-ink-primary font-medium'
                  : 'text-ink-secondary hover:bg-surface-subtle/70 hover:text-ink-primary'
              }`}
            >
              <span className="flex items-center gap-2 min-w-0">
                <Monitor className="h-3.5 w-3.5 text-ink-muted shrink-0" aria-hidden="true" />
                <span className="truncate">跟随系统</span>
              </span>
              <span className="flex items-center gap-1.5 shrink-0">
                {systemPresetName && (
                  <span className="text-[11px] text-ink-muted">{systemPresetName}</span>
                )}
                {isSystemMode && (
                  <Check className="h-3.5 w-3.5 text-ink-primary shrink-0" aria-hidden="true" />
                )}
              </span>
            </PopoverMenuRadioItem>
            <PopoverMenuSeparator className="my-1 h-px bg-border-subtle" />
          </>
        )}
        {THEME_PRESETS.map((preset) => {
          const selected = !isSystemMode && preset.id === activeTheme;
          return (
            <PopoverMenuRadioItem
              key={preset.id}
              value={preset.id}
              className={`w-full flex items-center justify-between gap-2 rounded-lg px-2.5 min-h-[40px] lg:min-h-0 py-2 text-left text-xs focus:outline-none focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-[-2px] focus-visible:outline-[var(--focus-ring-color)] cursor-pointer transition-colors duration-100 data-[highlighted]:bg-surface-subtle data-[highlighted]:text-ink-primary ${
                selected
                  ? 'bg-surface-subtle text-ink-primary font-medium'
                  : 'text-ink-secondary hover:bg-surface-subtle/70 hover:text-ink-primary'
              }`}
            >
              <span className="flex items-center gap-2 min-w-0">
                <span
                  aria-hidden="true"
                  className="h-3.5 w-3.5 rounded-full border border-border-strong shrink-0"
                  style={{ backgroundColor: preset.swatches.bg }}
                />
                <span className="truncate">{preset.name}</span>
              </span>
              {selected && (
                <Check className="h-3.5 w-3.5 text-ink-primary shrink-0" aria-hidden="true" />
              )}
            </PopoverMenuRadioItem>
          );
        })}
      </PopoverMenuRadioGroup>
    </PopoverMenu>
  );
});
