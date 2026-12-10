export interface ProgressBarProps {
  label: string;
  value?: number | null;
  valueText?: string;
  min?: number;
  max?: number;
  minFillPercent?: number;
  trackClassName?: string;
  fillClassName?: string;
  indeterminateClassName?: string;
}

export function ProgressBar({
  label,
  value = null,
  valueText,
  min = 0,
  max = 100,
  minFillPercent = 0,
  trackClassName = 'h-1.5 w-full overflow-hidden rounded-full bg-blue-100 dark:bg-zinc-800',
  fillClassName = 'h-full rounded-full bg-blue-600 dark:bg-blue-500 transition-all duration-500',
  indeterminateClassName = 'h-full w-2/5 rounded-full bg-blue-500/90 animate-pulse',
}: ProgressBarProps) {
  const isDeterminate = typeof value === 'number' && Number.isFinite(value);
  const clamped = isDeterminate ? Math.min(max, Math.max(min, value)) : undefined;
  const pct =
    clamped !== undefined && max > min
      ? Math.min(100, Math.max(minFillPercent, ((clamped - min) / (max - min)) * 100))
      : undefined;

  return (
    <div
      role="progressbar"
      aria-label={label}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={clamped !== undefined ? Math.round(clamped) : undefined}
      aria-valuetext={valueText}
      className={trackClassName}
    >
      {pct !== undefined ? (
        <div className={fillClassName} style={{ width: `${pct}%` }} />
      ) : (
        <div className={indeterminateClassName} />
      )}
    </div>
  );
}
