export type ProgressBarTone = 'good' | 'warn' | 'bad' | 'neutral';

const PROGRESS_TONE_FILL_CLS: Record<ProgressBarTone, string> = {
  good: 'bg-indicator-good',
  warn: 'bg-indicator-warn',
  bad: 'bg-indicator-bad',
  neutral: 'bg-indicator-neutral',
};

export interface ProgressBarProps {
  label: string;
  value?: number | null;
  valueText?: string;
  min?: number;
  max?: number;
  minFillPercent?: number;
  tone?: ProgressBarTone;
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
  tone = 'good',
  trackClassName = 'h-1.5 w-full overflow-hidden rounded-full bg-surface-subtle',
  fillClassName,
  indeterminateClassName,
}: ProgressBarProps) {
  const toneFillCls = PROGRESS_TONE_FILL_CLS[tone];
  const resolvedFillClassName =
    fillClassName ?? `h-full rounded-full ${toneFillCls} transition-all duration-500`;
  const resolvedIndeterminateClassName =
    indeterminateClassName ?? `h-full w-2/5 rounded-full ${toneFillCls} animate-pulse`;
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
        <div className={resolvedFillClassName} style={{ width: `${pct}%` }} />
      ) : (
        <div className={resolvedIndeterminateClassName} />
      )}
    </div>
  );
}
