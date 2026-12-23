export function Skeleton({ className = '' }: { className?: string }) {
  return <div aria-hidden="true" className={`skeleton-shimmer rounded-md ${className}`} />;
}

export interface SkeletonKpiCardProps {
  label?: string;
  showIcon?: boolean;
  className?: string;
}

export function SkeletonKpiCard({
  label = '加载中...',
  showIcon = false,
  className = '',
}: SkeletonKpiCardProps) {
  return (
    <div
      role="status"
      aria-busy="true"
      className={`rounded-xl border border-border-default surface-card px-5 py-4 space-y-3 ${className}`}
    >
      <span className="sr-only">{label}</span>
      <div className="flex items-center justify-between gap-2" aria-hidden="true">
        <Skeleton className="h-3.5 w-24" />
        {showIcon && <Skeleton className="h-8 w-8 rounded-lg shrink-0" />}
      </div>
      <Skeleton className="h-7 w-24" />
      <Skeleton className="h-3 w-32" />
    </div>
  );
}

const TEXT_LINE_WIDTHS = ['w-full', 'w-11/12', 'w-4/5', 'w-full', 'w-5/6', 'w-2/3'] as const;

export interface SkeletonTextBlockProps {
  lines?: number;
  label?: string;
  className?: string;
}

export function SkeletonTextBlock({
  lines = 8,
  label = '加载中...',
  className = 'p-4 space-y-2.5',
}: SkeletonTextBlockProps) {
  return (
    <div
      role="status"
      aria-busy="true"
      className={`rounded-lg border border-border-default bg-surface-subtle/40 ${className}`}
    >
      <span className="sr-only">{label}</span>
      {Array.from({ length: lines }, (_, idx) => (
        <Skeleton
          key={idx}
          className={`h-3.5 ${
            idx === lines - 1 ? 'w-2/5' : TEXT_LINE_WIDTHS[idx % TEXT_LINE_WIDTHS.length]
          }`}
        />
      ))}
    </div>
  );
}
