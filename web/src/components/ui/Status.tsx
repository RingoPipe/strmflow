import { useEffect, useState } from 'react';

export interface StatusDotProps {
  on: boolean;
  label?: string;
  statusText?: string;
  statusTextHidden?: boolean;
  pulse?: boolean;
  live?: boolean;
}

export function StatusDot({
  on,
  label,
  statusText,
  statusTextHidden = false,
  pulse = false,
  live = false,
}: StatusDotProps) {
  const [liveReady, setLiveReady] = useState(false);

  useEffect(() => {
    if (!live) return;
    setLiveReady(true);
  }, [live]);

  return (
    <span
      role={live ? 'status' : undefined}
      aria-live={live ? (liveReady ? 'polite' : 'off') : undefined}
      aria-atomic={live ? 'true' : undefined}
      className="inline-flex items-center gap-1.5 text-xs leading-none"
    >
      <span className="relative inline-flex h-3.5 w-3.5 shrink-0 items-center justify-center">
        {on && pulse && (
          <span
            aria-hidden="true"
            className="status-pulse-ring absolute inset-0.5 rounded-full bg-emerald-500/50"
          />
        )}
        {on ? (
          <svg
            aria-hidden="true"
            data-status-icon="on"
            viewBox="0 0 20 20"
            fill="currentColor"
            className="relative h-3.5 w-3.5 text-emerald-500 dark:text-emerald-400 transition-colors duration-200"
          >
            <path
              fillRule="evenodd"
              clipRule="evenodd"
              d="M10 18a8 8 0 100-16 8 8 0 000 16zm3.707-9.293a1 1 0 00-1.414-1.414L9 10.586 7.707 9.293a1 1 0 00-1.414 1.414l2 2a1 1 0 001.414 0l4-4z"
            />
          </svg>
        ) : (
          <svg
            aria-hidden="true"
            data-status-icon="off"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            className="relative h-3.5 w-3.5 text-slate-400 dark:text-zinc-500 transition-colors duration-200"
          >
            <circle cx="12" cy="12" r="9" />
            <path d="M8.5 12h7" strokeLinecap="round" />
          </svg>
        )}
      </span>
      {label && <span className={on ? 'text-ink-secondary' : 'text-ink-muted'}>{label}</span>}
      {statusText &&
        (statusTextHidden ? (
          <span className="sr-only">{statusText}</span>
        ) : (
          <span
            className={`text-[11px] font-medium ${
              on ? 'text-emerald-700 dark:text-emerald-400' : 'text-ink-muted'
            }`}
          >
            {label ? `· ${statusText}` : statusText}
          </span>
        ))}
    </span>
  );
}

export function Skeleton({ className = '' }: { className?: string }) {
  return <div aria-hidden="true" className={`skeleton-shimmer rounded-md ${className}`} />;
}
