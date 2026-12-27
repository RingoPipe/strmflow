import { useLayoutEffect, useRef, useState } from 'react';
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
  const buttonRefs = useRef<Array<HTMLButtonElement | null>>([]);
  buttonRefs.current.length = options.length;
  const [indicator, setIndicator] = useState<{ left: number; width: number } | null>(null);

  const isXs = size === 'xs';
  const containerSizeCls = isXs ? 'h-7 max-lg:h-11 p-[2px]' : 'h-8 max-lg:h-11 p-[3px]';
  const thumbInsetCls = isXs
    ? 'top-[2px] bottom-[2px] rounded-[6px]'
    : 'top-[3px] bottom-[3px] rounded-[5px]';
  const buttonSizeCls = isXs ? 'px-2 text-[11.5px] rounded-[6px]' : 'px-2.5 text-xs rounded-[5px]';

  const activeIdx = options.findIndex((opt) => opt.value === value);

  useLayoutEffect(() => {
    const activeBtn = activeIdx >= 0 ? buttonRefs.current[activeIdx] : null;
    if (!activeBtn) {
      setIndicator(null);
      return;
    }
    const nextLeft = activeBtn.offsetLeft;
    const nextWidth = activeBtn.offsetWidth;
    if (nextWidth > 0) {
      setIndicator((prev) =>
        prev && prev.left === nextLeft && prev.width === nextWidth
          ? prev
          : { left: nextLeft, width: nextWidth }
      );
    }
  }, [activeIdx, options.length, size]);

  const handleKeyDown = (event: React.KeyboardEvent<HTMLButtonElement>, index: number) => {
    if (options.length <= 1 || event.altKey || event.ctrlKey || event.metaKey) return;
    let nextIndex: number | null = null;
    if (event.key === 'ArrowRight') {
      nextIndex = (index + 1) % options.length;
    } else if (event.key === 'ArrowLeft') {
      nextIndex = (index - 1 + options.length) % options.length;
    } else if (event.key === 'Home') {
      nextIndex = 0;
    } else if (event.key === 'End') {
      nextIndex = options.length - 1;
    }
    if (nextIndex === null) return;
    event.preventDefault();
    buttonRefs.current[nextIndex]?.focus();
    const nextOption = options[nextIndex];
    if (nextOption && nextOption.value !== value) {
      onChange(nextOption.value);
    }
  };

  return (
    <div
      role="group"
      aria-label={ariaLabel}
      className={`relative inline-flex items-center rounded-lg border border-border-default bg-surface-subtle shrink-0 ${containerSizeCls} ${className}`.trim()}
    >
      {indicator && (
        <span
          aria-hidden="true"
          style={{
            width: `${indicator.width}px`,
            transform: `translate3d(${indicator.left}px, 0, 0)`,
          }}
          className={`pointer-events-none absolute left-0 bg-surface-card dark:bg-surface-elevated shadow-card transition-[transform,width] duration-200 ease-[var(--ease-spring)] ${thumbInsetCls}`}
        />
      )}
      {options.map((opt, idx) => {
        const active = opt.value === value;
        return (
          <button
            key={opt.value}
            ref={(el) => {
              buttonRefs.current[idx] = el;
            }}
            type="button"
            aria-pressed={active}
            onClick={() => onChange(opt.value)}
            onKeyDown={(e) => handleKeyDown(e, idx)}
            className={`relative z-10 inline-flex items-center justify-center gap-1.5 h-full leading-none font-medium transition-colors duration-150 whitespace-nowrap ${buttonSizeCls} ${
              active
                ? indicator
                  ? 'text-ink-primary'
                  : 'bg-surface-card dark:bg-surface-elevated text-ink-primary shadow-card'
                : 'text-ink-secondary hover:text-ink-primary'
            }`}
          >
            <span className="inline-flex items-center gap-1.5">{opt.label}</span>
            {opt.badge !== undefined && (
              <span className="text-[10.5px] leading-none text-ink-muted tabular-nums">
                {opt.badge}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
}
