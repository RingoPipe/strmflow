import { Check } from 'lucide-react';
import type { AppConfig } from '../../types';
import { THEME_PRESETS, useTheme } from '../../hooks/useTheme';
import { setBrandIcon } from '../../stores/brandIconStore';
import { BRAND_ICON_PRESETS, normalizeBrandIcon, type BrandIconId } from '../shell/brandIcons';
import { BrandLogo } from '../shell/BrandLogo';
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

export function AuthSecuritySection({ draft, onChange }: AuthSecuritySectionProps) {
  const activeBrandIcon = normalizeBrandIcon(draft.server.brand_icon);
  const { theme, setTheme } = useTheme();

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
        tip="4 套低彩度中性主题实时切换，自动保存至当前浏览器本地偏好"
        group
      >
        <div
          role="radiogroup"
          aria-label="界面主题配色"
          className="grid grid-cols-2 sm:grid-cols-4 gap-2.5 pt-0.5"
        >
          {THEME_PRESETS.map((preset) => {
            const selected = theme === preset.id;
            return (
              <label
                key={preset.id}
                className={`group block cursor-pointer rounded-lg border p-2.5 text-left transition-colors duration-150 focus-within:outline focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-[color:var(--focus-ring-color)] ${
                  selected
                    ? 'border-ink-primary bg-surface-subtle'
                    : 'border-border-default surface-card hover:border-border-strong'
                }`}
              >
                <input
                  type="radio"
                  name="system_theme_preset"
                  value={preset.id}
                  checked={selected}
                  onChange={() => setTheme(preset.id)}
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
          })}
        </div>
      </FormRow>
      <FormRow
        label="品牌图标风格"
        tip="实时预览并同步至侧栏、顶栏、登录页与浏览器标签页，保存后跨设备生效"
        group
      >
        <div
          role="radiogroup"
          aria-label="品牌图标风格"
          className="grid grid-cols-1 sm:grid-cols-2 gap-2.5 pt-0.5"
        >
          {BRAND_ICON_PRESETS.map((preset) => {
            const selected = activeBrandIcon === preset.id;
            return (
              <label
                key={preset.id}
                className={`group flex cursor-pointer items-center gap-3 rounded-lg border px-3 py-2.5 text-left transition-colors duration-150 focus-within:outline focus-within:outline-2 focus-within:outline-offset-2 focus-within:outline-[color:var(--focus-ring-color)] ${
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
