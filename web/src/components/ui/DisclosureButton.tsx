import React from 'react';

export interface DisclosureButtonProps extends Omit<
  React.ButtonHTMLAttributes<HTMLButtonElement>,
  'type' | 'aria-expanded' | 'aria-controls'
> {
  expanded: boolean;
  controlsId?: string;
}

export const DisclosureButton = React.forwardRef<HTMLButtonElement, DisclosureButtonProps>(
  function DisclosureButton({ expanded, controlsId, className = '', children, ...props }, ref) {
    return (
      <button
        ref={ref}
        type="button"
        aria-expanded={expanded}
        aria-controls={expanded ? controlsId : undefined}
        {...props}
        className={`focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 ${className}`.trim()}
      >
        {children}
      </button>
    );
  }
);
