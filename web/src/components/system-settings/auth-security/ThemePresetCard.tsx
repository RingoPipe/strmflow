import { Check } from 'lucide-react';
import type { ThemePresetMeta } from '../../../hooks/useTheme';

interface ThemePresetCardProps {
  preset: ThemePresetMeta;
  name: string;
  selected: boolean;
  onSelect: () => void;
}

export function ThemePresetCard({ preset, name, selected, onSelect }: ThemePresetCardProps) {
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
