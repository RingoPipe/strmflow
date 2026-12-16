import type React from 'react';

export interface PageHeaderProps {
  title: string;
  description?: React.ReactNode;
  count?: number | string;
  meta?: React.ReactNode;
  actions?: React.ReactNode;
  className?: string;
}

export function PageHeader({
  title,
  description,
  count,
  meta,
  actions,
  className = '',
}: PageHeaderProps) {
  return (
    <div
      className={`flex flex-wrap items-end justify-between gap-4 ${className}`.trim()}
      data-testid="page-header"
    >
      <div className="min-w-0 space-y-1">
        <div className="flex flex-wrap items-center gap-2.5">
          <h2 className="text-[22px] sm:text-[24px] leading-tight font-semibold tracking-[-0.03em] text-ink-primary">
            {title}
          </h2>
          {count !== undefined && (
            <span className="inline-flex items-center rounded-full bg-surface-subtle border border-border-subtle px-2 py-0.5 font-mono text-[11.5px] leading-none text-ink-secondary tabular-nums">
              {count}
            </span>
          )}
          {meta}
        </div>
        {description && (
          <p className="text-[13px] leading-relaxed text-ink-muted max-w-3xl">{description}</p>
        )}
      </div>
      {actions && (
        <div className="flex flex-wrap items-center gap-2 max-w-full w-full sm:w-auto">
          {actions}
        </div>
      )}
    </div>
  );
}
