import type React from 'react';

export interface MetaTagProps {
  children: React.ReactNode;
  className?: string;
  title?: string;
}

export function MetaTag({ children, className = '', title }: MetaTagProps) {
  return (
    <span
      title={title}
      className={`inline-flex items-center gap-1 rounded-[5px] border border-border-default bg-surface-subtle px-1.5 py-0.5 font-mono text-[11px] leading-[15px] text-ink-secondary whitespace-nowrap tabular-nums ${className}`.trim()}
    >
      {children}
    </span>
  );
}

export type StatusTone = 'good' | 'warn' | 'bad' | 'neutral';

const DOT_TONE_CLS: Record<StatusTone, string> = {
  good: 'bg-indicator-good',
  warn: 'bg-indicator-warn',
  bad: 'bg-indicator-bad',
  neutral: 'bg-indicator-neutral',
};

const PULSE_TONE_CLS: Record<StatusTone, string> = {
  good: 'border-indicator-good/60',
  warn: 'border-indicator-warn/60',
  bad: 'border-indicator-bad/60',
  neutral: 'border-indicator-neutral/50',
};

export interface StatusDotLabelProps {
  tone: StatusTone;
  label: React.ReactNode;
  pulse?: boolean;
  className?: string;
  labelClassName?: string;
}

export function StatusDotLabel({
  tone,
  label,
  pulse = false,
  className = '',
  labelClassName = 'text-ink-secondary',
}: StatusDotLabelProps) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 text-xs leading-none whitespace-nowrap ${className}`.trim()}
    >
      <span className="relative inline-flex h-1.5 w-1.5 shrink-0">
        {pulse && (
          <span
            aria-hidden="true"
            className={`status-pulse-ring absolute -inset-[3px] rounded-full border ${PULSE_TONE_CLS[tone]}`}
          />
        )}
        <span
          aria-hidden="true"
          className={`relative inline-block h-1.5 w-1.5 rounded-full ${DOT_TONE_CLS[tone]}`}
        />
      </span>
      <span className={labelClassName}>{label}</span>
    </span>
  );
}
