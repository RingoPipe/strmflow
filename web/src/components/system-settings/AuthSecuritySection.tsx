import { Check, Monitor, Moon, Sun } from 'lucide-react';
import type { AppConfig } from '../../types';
import {
  DARK_THEME_PRESETS,
  LIGHT_THEME_PRESETS,
  THEME_PRESETS,
  useTheme,
  type DarkThemeId,
  type LightThemeId,
  type ThemeMode,
  type ThemePresetMeta,
} from '../../hooks/useTheme';
import { setBrandIcon } from '../../stores/brandIconStore';
import { BRAND_ICON_PRESETS, normalizeBrandIcon, type BrandIconId } from '../shell/brandIcons';
import { BrandLogo } from '../shell/BrandLogo';
import { SegmentedControl } from '../ui/PrecisionPrimitives';
import {
  FieldInput,
  FormRow,
  SecretInput,
  Switch,
  btnSecondaryCls,
  inputCls,
} from '../UiPrimitives';

interface AuthSecuritySectionProps {
  draft: AppConfig;
  onChange: (next: AppConfig) => void;
}

const THEME_MODE_OPTIONS: ReadonlyArray<{ value: ThemeMode; label: string }> = [
  { value: 'system', label: '跟随系统' },
  { value: 'fixed', label: '固定主题' },
];

function ThemePresetCard({
  preset,
  name,
  selected,
  onSelect,
}: {
  preset: ThemePresetMeta;
  name: string;
  selected: boolean;
  onSelect: () => void;
}) {
  return (
    <label
      className={`group relative block cursor-pointer rounded-lg border p-2.5 text-left transition-colors duration-150 has-[:focus-visible]:outline has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-[color:var(--focus-ring-color)] ${
        selected
          ? 'border-ink-primary bg-surface-subtle'
          : 'border-border-default surface-card hover:border-border-strong'
      }`}
    >
      <input
        type="radio"
        name={name}
        value={preset.id}
        checked={selected}
        onChange={onSelect}
        className="sr-only"
      />
      <div
        aria-hidden="true"
        className="h-10 rounded-md border mb-2 flex overflow-hidden"
        style={{
          backgroundColor: preset.swatches.bg,
          borderColor: 'rgba(128,128,128,0.2)',
        }}
      >
        <div
          className="w-1/3 h-full border-r"
          style={{
            backgroundColor: preset.swatches.rail,
            borderColor: 'rgba(128,128,128,0.16)',
          }}
        />
        <div className="flex-1 p-1.5">
          <div
            className="h-full rounded p-1 flex items-center"
            style={{
              backgroundColor: preset.swatches.card,
              border: '1px solid rgba(128,128,128,0.16)',
            }}
          >
            <div
              className="h-1.5 w-6 rounded-sm"
              style={{ backgroundColor: preset.swatches.accent }}
            />
          </div>
        </div>
      </div>
      <div className="flex items-center justify-between gap-1">
        <span className="text-xs font-semibold text-ink-primary">{preset.name}</span>
        {selected && (
          <span className="inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-surface-accent text-ink-accent">
            <Check className="h-2.5 w-2.5" aria-hidden="true" />
          </span>
        )}
      </div>
    </label>
  );
}

export function AuthSecuritySection({ draft, onChange }: AuthSecuritySectionProps) {
  const activeBrandIcon = normalizeBrandIcon(draft.server.brand_icon);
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

  const handleSelectBrandIcon = (iconId: BrandIconId) => {
    setBrandIcon(iconId, { persistLocal: false });
    onChange({
      ...draft,
      server: {
        ...draft.server,
        brand_icon: iconId,
      },
    });
  };

  return (
    <div className="max-w-2xl space-y-1">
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
                      onSelect={() => setLightTheme(preset.id as LightThemeId)}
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
                      onSelect={() => setDarkTheme(preset.id as DarkThemeId)}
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
      <FormRow
        label="品牌图标风格"
        tip="实时预览并同步至侧栏、顶栏、登录页与浏览器标签页，保存后跨设备生效"
        group
      >
        <div className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 pt-0.5">
          {BRAND_ICON_PRESETS.map((preset) => {
            const selected = activeBrandIcon === preset.id;
            return (
              <label
                key={preset.id}
                className={`group relative flex cursor-pointer items-center gap-3 rounded-lg border px-3 py-2.5 text-left transition-colors duration-150 has-[:focus-visible]:outline has-[:focus-visible]:outline-2 has-[:focus-visible]:outline-offset-2 has-[:focus-visible]:outline-[color:var(--focus-ring-color)] ${
                  selected
                    ? 'border-ink-primary bg-surface-subtle'
                    : 'border-border-default surface-card hover:border-border-strong'
                }`}
              >
                <input
                  type="radio"
                  name="system_brand_icon_preset"
                  value={preset.id}
                  checked={selected}
                  onChange={() => handleSelectBrandIcon(preset.id)}
                  className="sr-only"
                />
                <BrandLogo variant={preset.id} className="h-8 w-8 shrink-0" />
                <span className="min-w-0 flex-1 text-xs font-semibold text-ink-primary">
                  {preset.name}
                </span>
                {selected && (
                  <span className="inline-flex h-4 w-4 shrink-0 items-center justify-center rounded-full bg-surface-accent text-ink-accent">
                    <Check className="h-2.5 w-2.5" aria-hidden="true" />
                  </span>
                )}
              </label>
            );
          })}
        </div>
      </FormRow>
      <FormRow label="登录密码鉴权">
        <div className="pt-1">
          <Switch
            checked={draft.auth.enabled}
            onChange={(v) => onChange({ ...draft, auth: { ...draft.auth, enabled: v } })}
          />
        </div>
      </FormRow>
      <FormRow label="管理员账号">
        <FieldInput
          required
          value={draft.auth.username}
          onChange={(e) =>
            onChange({ ...draft, auth: { ...draft.auth, username: e.target.value } })
          }
          className={inputCls}
        />
      </FormRow>
      <FormRow label="管理员密码">
        <SecretInput
          value={draft.auth.password}
          onChange={(v) => onChange({ ...draft, auth: { ...draft.auth, password: v } })}
          placeholder="留空保持不变"
        />
      </FormRow>
      <FormRow label="API Bearer Token">
        <div className="flex gap-1.5">
          <div className="flex-1">
            <SecretInput
              value={draft.auth.api_token}
              onChange={(v) => onChange({ ...draft, auth: { ...draft.auth, api_token: v } })}
              placeholder="留空保持不变"
            />
          </div>
          <button
            type="button"
            onClick={() =>
              onChange({
                ...draft,
                auth: { ...draft.auth, api_token: crypto.randomUUID() },
              })
            }
            className={btnSecondaryCls}
          >
            重新生成
          </button>
        </div>
      </FormRow>
      <FormRow label="限制域名访问" tip="仅允许通过下方配置的公网域名访问面板">
        <div className="pt-1">
          <Switch
            checked={draft.server.restrict_to_domain ?? false}
            onChange={(v) =>
              onChange({
                ...draft,
                server: { ...draft.server, restrict_to_domain: v },
              })
            }
          />
        </div>
      </FormRow>
      <FormRow label="启用内置 SSL">
        <div className="pt-1">
          <Switch
            checked={draft.server.ssl_enabled ?? false}
            onChange={(v) => onChange({ ...draft, server: { ...draft.server, ssl_enabled: v } })}
          />
        </div>
      </FormRow>
      {draft.server.ssl_enabled && (
        <>
          <FormRow label="SSL 证书路径">
            <FieldInput
              value={draft.server.ssl_cert_path || ''}
              onChange={(e) =>
                onChange({
                  ...draft,
                  server: { ...draft.server, ssl_cert_path: e.target.value },
                })
              }
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
          <FormRow label="SSL 私钥路径">
            <FieldInput
              value={draft.server.ssl_key_path || ''}
              onChange={(e) =>
                onChange({
                  ...draft,
                  server: { ...draft.server, ssl_key_path: e.target.value },
                })
              }
              className={`${inputCls} font-mono text-xs`}
            />
          </FormRow>
        </>
      )}
    </div>
  );
}
