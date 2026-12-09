import React, { useId } from 'react';

export function Toolbar({
  title,
  count,
  left,
  right,
}: {
  title?: string;
  count?: number;
  left?: React.ReactNode;
  right?: React.ReactNode;
}) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3">
      <div className="flex flex-wrap items-center gap-2.5">
        {(title !== undefined || count !== undefined) && (
          <div className="flex items-center gap-2 mr-1">
            {title && (
              <h2 className="text-base font-semibold tracking-tight text-slate-900 dark:text-zinc-100">
                {title}
              </h2>
            )}
            {count !== undefined && (
              <span className="inline-flex items-center rounded-full bg-slate-100 dark:bg-zinc-800 px-2 py-0.5 text-xs font-medium text-slate-600 dark:text-zinc-300 tabular-nums">
                {count} 条
              </span>
            )}
          </div>
        )}
        {left}
      </div>
      {right && <div className="flex flex-wrap items-center gap-2">{right}</div>}
    </div>
  );
}

export function Panel({
  title,
  headingLevel = 'h2',
  right,
  children,
  noPad = false,
  collapsed = false,
  className = '',
}: {
  title?: React.ReactNode;
  headingLevel?: 'h2' | 'h3' | 'h4';
  right?: React.ReactNode;
  children?: React.ReactNode;
  noPad?: boolean;
  collapsed?: boolean;
  className?: string;
}) {
  const headingId = useId();
  const HeadingTag = headingLevel;
  const containerClass = `w-full rounded-xl border border-slate-200/85 dark:border-zinc-800/90 surface-card transition-shadow duration-200 ${className}`;

  const content = (
    <>
      {(title || right) && (
        <div
          className={`flex flex-wrap items-center justify-between gap-2.5 px-5 py-3.5 ${
            collapsed ? '' : 'border-b border-slate-200/75 dark:border-zinc-800/85'
          }`}
        >
          {title && (
            <HeadingTag
              id={headingId}
              className="text-[13.5px] font-semibold leading-snug tracking-tight text-slate-800 dark:text-zinc-100"
            >
              {title}
            </HeadingTag>
          )}
          {right && <div className="flex flex-wrap items-center gap-2">{right}</div>}
        </div>
      )}
      {!collapsed && (
        <div
          className={
            noPad ? `overflow-hidden ${title || right ? 'rounded-b-xl' : 'rounded-xl'}` : 'p-5'
          }
        >
          {children}
        </div>
      )}
    </>
  );

  if (title) {
    return (
      <section aria-labelledby={headingId} className={containerClass}>
        {content}
      </section>
    );
  }

  return <div className={containerClass}>{content}</div>;
}
