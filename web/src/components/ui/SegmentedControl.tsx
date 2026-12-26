import type React from 'react';

export interface SegmentedOption<T extends string> {
  value: T;
  label: React.ReactNode;
  badge?: number | string;
}

export interface SegmentedControlProps<T extends string> {
  value: T;
  onChange: (next: T) => void;
  options: ReadonlyArray<SegmentedOption<T>>;
  ariaLabel: string;
  size?: 'xs' | 'sm';
  className?: string;
}

export function SegmentedControl<T extends string>({
  value,
  onChange,
  options,
  ariaLabel,
  size = 'sm',
  className = '',
}: SegmentedControlProps<T>) {
  const padCls = size === 'xs' ? 'px-2 py-1 text-[11.5px]' : 'px-2.5 py-1 text-xs';
  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className={`inline-flex items-center rounded-lg border border-border-default bg-surface-subtle p-0.5 ${className}`.trim()}
    >
      {options.map((opt) => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            type="button"
            aria-pressed={active}
            onClick={() => onChange(opt.value)}
            className={`inline-flex items-center gap-1.5 rounded-[6px] font-medium transition-[color,background-color,box-shadow] duration-150 whitespace-nowrap ${padCls} ${
              active
                ? 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                : 'text-ink-secondary hover:text-ink-primary'
            }`}
          >
            <span>{opt.label}</span>
            {opt.badge !== undefined && (
              <span className="font-mono text-[10.5px] text-ink-muted tabular-nums">
                {opt.badge}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
