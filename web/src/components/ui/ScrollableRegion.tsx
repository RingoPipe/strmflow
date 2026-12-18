import React from 'react';

export type ScrollableRegionElement = 'div' | 'pre' | 'code';

export interface ScrollableRegionProps extends Omit<React.HTMLAttributes<HTMLElement>, 'role'> {
  as?: ScrollableRegionElement;
  label: string;
  role?: React.AriaRole;
  children: React.ReactNode;
}

export const ScrollableRegion = React.forwardRef<HTMLElement, ScrollableRegionProps>(
  function ScrollableRegion(props, ref) {
    const { as = 'div', label, className = '', tabIndex = 0, children, role, ...restProps } = props;
    const resolvedRole = 'role' in props ? role : 'region';

    return React.createElement(
      as,
      {
        ...restProps,
        ref,
        tabIndex,
        role: resolvedRole,
        'aria-label': label,
        className: `focus-visible:outline-offset-[-2px] ${className}`.trim(),
      },
      children
    );
  }
);
