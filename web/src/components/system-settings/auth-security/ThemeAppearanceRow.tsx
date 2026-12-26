import { Monitor, Moon, Sun } from 'lucide-react';
import {
  DARK_THEME_PRESETS,
  isDarkTheme,
  LIGHT_THEME_PRESETS,
  THEME_PRESETS,
  useTheme,
  type ThemeMode,
} from '../../../hooks/useTheme';
import { FormRow } from '../../ui/FormControls';
import { SegmentedControl } from '../../ui/SegmentedControl';
import { ThemePresetCard } from './ThemePresetCard';

const THEME_MODE_OPTIONS: ReadonlyArray<{ value: ThemeMode; label: string }> = [
  { value: 'system', label: '跟随系统' },
  { value: 'fixed', label: '固定主题' },
];

export function ThemeAppearanceRow() {
  const {
    theme,
    mode,
    systemDark,
    lightTheme,
    darkTheme,
    setTheme,
    setMode,
    setLightTheme,
    setDarkTheme,
  } = useTheme();

  return (
    <FormRow
      label="界面主题配色"
      tip="支持跟随系统自动切换自选日间/夜间预设，或锁定固定主题，偏好自动保存至当前浏览器"
      group
    >
      <div className="space-y-3 pt-0.5">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <SegmentedControl
            ariaLabel="主题模式"
            value={mode}
            onChange={setMode}
            options={THEME_MODE_OPTIONS}
          />
          {mode === 'system' && (
            <span className="inline-flex items-center gap-1.5 text-[11.5px] text-ink-muted">
              <Monitor className="h-3.5 w-3.5 shrink-0 text-ink-subtle" aria-hidden="true" />
              <span>当前系统：{systemDark ? '夜间' : '日间'}</span>
            </span>
          )}
        </div>

        {mode === 'system' ? (
          <div className="grid grid-cols-1 sm:grid-cols-2 gap-3">
            <fieldset className="space-y-2 rounded-lg border border-border-default surface-card p-3">
              <legend className="sr-only">日间预设</legend>
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-secondary">
                  <Sun className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
                  <span>日间预设</span>
                </span>
                {!systemDark && (
                  <span className="rounded bg-surface-subtle px-1.5 py-0.5 text-[10.5px] font-medium text-ink-primary">
                    当前生效
                  </span>
                )}
              </div>
              <div className="grid grid-cols-2 gap-2">
                {LIGHT_THEME_PRESETS.map((preset) => (
                  <ThemePresetCard
                    key={preset.id}
                    preset={preset}
                    name="system_theme_light_preset"
                    selected={lightTheme === preset.id}
                    onSelect={() => {
                      if (!isDarkTheme(preset.id)) {
                        setLightTheme(preset.id);
                      }
                    }}
                  />
                ))}
              </div>
            </fieldset>

            <fieldset className="space-y-2 rounded-lg border border-border-default surface-card p-3">
              <legend className="sr-only">夜间预设</legend>
              <div className="flex items-center justify-between gap-2">
                <span className="inline-flex items-center gap-1.5 text-xs font-medium text-ink-secondary">
                  <Moon className="h-3.5 w-3.5 text-ink-muted" aria-hidden="true" />
                  <span>夜间预设</span>
                </span>
                {systemDark && (
                  <span className="rounded bg-surface-subtle px-1.5 py-0.5 text-[10.5px] font-medium text-ink-primary">
                    当前生效
                  </span>
                )}
              </div>
              <div className="grid grid-cols-2 gap-2">
                {DARK_THEME_PRESETS.map((preset) => (
                  <ThemePresetCard
                    key={preset.id}
                    preset={preset}
                    name="system_theme_dark_preset"
                    selected={darkTheme === preset.id}
                    onSelect={() => {
                      if (isDarkTheme(preset.id)) {
                        setDarkTheme(preset.id);
                      }
                    }}
                  />
                ))}
              </div>
            </fieldset>
          </div>
        ) : (
          <div className="grid grid-cols-2 sm:grid-cols-4 gap-2.5">
            {THEME_PRESETS.map((preset) => (
              <ThemePresetCard
                key={preset.id}
                preset={preset}
                name="system_theme_preset"
                selected={theme === preset.id}
                onSelect={() => setTheme(preset.id)}
              />
            ))}
          </div>
        )}
      </div>
    </FormRow>
  );
}
