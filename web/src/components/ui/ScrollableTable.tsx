import React from 'react';
import { stickyActionScrollCls, stickyHeaderScrollCls } from './styles';

export interface ScrollableTableProps extends Omit<
  React.HTMLAttributes<HTMLDivElement>,
  'children' | 'role'
> {
  label: string;
  caption?: string;
  tableClassName?: string;
  hasStickyHeader?: boolean;
  hasStickyActionColumn?: boolean;
  children: React.ReactNode;
}

export const ScrollableTable = React.forwardRef<HTMLDivElement, ScrollableTableProps>(
  function ScrollableTable(
    {
      label,
      caption,
      tableClassName = 'w-full border-collapse',
      hasStickyHeader = false,
      hasStickyActionColumn = false,
      className = '',
      children,
      ...divProps
    },
    ref
  ) {
    const stickyClasses = [
      hasStickyHeader ? stickyHeaderScrollCls : '',
      hasStickyActionColumn ? stickyActionScrollCls : '',
    ]
      .filter(Boolean)
      .join(' ');

    return (
      <div
        ref={ref}
        tabIndex={0}
        role="region"
        aria-label={label}
        {...divProps}
        className={`w-full max-w-full min-w-0 overflow-x-auto overscroll-x-contain focus-visible:outline-offset-[-2px] ${stickyClasses} ${className}`
          .replace(/\s+/g, ' ')
          .trim()}
      >
        <table className={tableClassName}>
          <caption className="sr-only">{caption ?? label}</caption>
          {children}
        </table>
      </div>
    );
  }
);
