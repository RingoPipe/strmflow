import React, { useId } from 'react';
import { CollapsiblePanel } from './CollapsiblePanel';

export interface ToolbarProps {
  title?: string;
  count?: number;
  left?: React.ReactNode;
  right?: React.ReactNode;
}

export function Toolbar({ title, count, left, right }: ToolbarProps) {
  return (
    <div className="flex flex-wrap items-center justify-between gap-3">
      <div className="flex flex-wrap items-center gap-2.5">
        {(title !== undefined || count !== undefined) && (
          <div className="flex items-center gap-2 mr-1">
            {title && (
              <h2 className="text-base font-semibold tracking-tight text-ink-primary">{title}</h2>
            )}
            {count !== undefined && (
              <span className="inline-flex items-center rounded-full bg-surface-badge px-2 py-0.5 text-xs font-medium text-ink-badge tabular-nums">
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

interface PanelBaseProps {
  headingLevel?: 'h2' | 'h3' | 'h4';
  count?: number | string;
  right?: React.ReactNode;
  children?: React.ReactNode;
  noPad?: boolean;
  collapsed?: boolean;
  className?: string;
}

export type PanelProps =
  | (PanelBaseProps & {
      title: NonNullable<React.ReactNode>;
      decorative?: false;
    })
  | (PanelBaseProps & {
      title?: undefined;
      decorative: true;
    });

export function Panel({
  title,
  headingLevel = 'h2',
  count,
  right,
  children,
  noPad = false,
  collapsed,
  className = '',
}: PanelProps) {
  const headingId = useId();
  const HeadingTag = headingLevel;
  const hasHeader = Boolean(title || right || count !== undefined);
  const isCollapsible = collapsed !== undefined;
  const isCollapsed = Boolean(collapsed);
  const containerClass =
    `w-full rounded-xl border border-border-default surface-card transition-shadow duration-200 ${className}`.trim();
  const bodyClass = noPad
    ? `overflow-hidden ${hasHeader ? 'rounded-b-[11px]' : 'rounded-[11px]'}`
    : 'p-5';

  const content = (
    <>
      {hasHeader && (
        <div
          className={`flex flex-wrap items-center justify-between gap-2.5 px-4 sm:px-5 py-2.5 ${
            isCollapsed ? '' : 'border-b border-border-subtle'
          }`}
        >
          {(title || count !== undefined) && (
            <div className="flex flex-wrap items-center gap-2 min-w-0">
              {title && (
                <HeadingTag
                  id={headingId}
                  className="text-[13.5px] font-semibold leading-snug tracking-tight text-ink-primary"
                >
                  {title}
                </HeadingTag>
              )}
              {count !== undefined && (
                <span className="inline-flex items-center rounded-full bg-surface-subtle border border-border-subtle px-2 py-0.5 text-[11px] leading-none text-ink-secondary tabular-nums">
                  {typeof count === 'number' ? `${count} 项` : count}
                </span>
              )}
            </div>
          )}
          {right && <div className="flex flex-wrap items-center gap-2">{right}</div>}
        </div>
      )}
      {isCollapsible ? (
        <CollapsiblePanel open={!isCollapsed}>
          <div className={bodyClass}>{children}</div>
        </CollapsiblePanel>
      ) : (
        <div className={bodyClass}>{children}</div>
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
