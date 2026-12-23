import { Check } from 'lucide-react';
import { setBrandIcon } from '../../../stores/brandIconStore';
import { BRAND_ICON_PRESETS, normalizeBrandIcon, type BrandIconId } from '../../shell/brandIcons';
import { BrandLogo } from '../../shell/BrandLogo';
import { FormRow } from '../../ui/FormControls';

interface BrandIconSelectorRowProps {
  brandIcon: string | undefined;
  onSelect: (iconId: BrandIconId) => void;
}

export function BrandIconSelectorRow({ brandIcon, onSelect }: BrandIconSelectorRowProps) {
  const activeBrandIcon = normalizeBrandIcon(brandIcon);

  const handleSelectBrandIcon = (iconId: BrandIconId) => {
    setBrandIcon(iconId, { persistLocal: false });
    onSelect(iconId);
  };

  return (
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
  );
}
