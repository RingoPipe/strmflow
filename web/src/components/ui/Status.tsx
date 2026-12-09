export function StatusDot({
  on,
  label,
  pulse = false,
}: {
  on: boolean;
  label?: string;
  pulse?: boolean;
}) {
  return (
    <span className="inline-flex items-center gap-1.5 text-xs leading-none">
      <span className="relative inline-flex h-2 w-2 shrink-0 items-center justify-center">
        {on && pulse && (
          <span
            aria-hidden="true"
            className="status-pulse-ring absolute inset-0 rounded-full bg-emerald-500/60"
          />
        )}
        <span
          className={`relative h-2 w-2 rounded-full transition-colors duration-200 ${
            on ? 'bg-emerald-500' : 'bg-slate-500 dark:bg-zinc-500'
          }`}
        />
      </span>
      {label && (
        <span className={on ? 'text-ink-secondary' : 'text-ink-muted'}>
          {label}
        </span>
      )}
    </span>
  );
}

export function Skeleton({ className = '' }: { className?: string }) {
  return (
    <div
      aria-hidden="true"
      className={`skeleton-shimmer rounded-md ${className}`}
    />
  );
}
