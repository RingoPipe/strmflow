import type { StatusTone } from './PrecisionPrimitives';

export interface RingGaugeProps {
  percent: number;
  size?: number;
  strokeWidth?: number;
  tone?: StatusTone;
  title?: string;
}

export function RingGauge({
  percent,
  size = 18,
  strokeWidth = 2.1,
  tone = 'good',
  title,
}: RingGaugeProps) {
  const clamped = Math.max(0, Math.min(100, Number.isFinite(percent) ? percent : 0));
  const half = size / 2;
  const radius = half - strokeWidth;
  const circumference = 2 * Math.PI * radius;
  const dashOffset = circumference * (1 - clamped / 100);

  const strokeCls =
    tone === 'good'
      ? 'stroke-emerald-600 dark:stroke-emerald-400'
      : tone === 'warn'
        ? 'stroke-amber-600 dark:stroke-amber-400'
        : tone === 'bad'
          ? 'stroke-red-600 dark:stroke-red-400'
          : 'stroke-ink-secondary';

  return (
    <svg
      width={size}
      height={size}
      viewBox={`0 0 ${size} ${size}`}
      aria-label={title}
      role={title ? 'img' : undefined}
      aria-hidden={title ? undefined : true}
      className="shrink-0 -rotate-90"
    >
      {title && <title>{title}</title>}
      <circle
        cx={half}
        cy={half}
        r={radius}
        fill="none"
        strokeWidth={strokeWidth}
        className="stroke-border-default"
      />
      <circle
        cx={half}
        cy={half}
        r={radius}
        fill="none"
        strokeWidth={strokeWidth}
        strokeLinecap="round"
        strokeDasharray={circumference}
        strokeDashoffset={dashOffset}
        className={`${strokeCls} transition-[stroke-dashoffset] duration-300 ease-[var(--ease-out-expo)]`}
      />
    </svg>
  );
}
