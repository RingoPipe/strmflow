import React from 'react';

export interface ToggleButtonGroupProps extends Omit<
  React.HTMLAttributes<HTMLDivElement>,
  'role' | 'aria-label'
> {
  ariaLabel: string;
}

export function ToggleButtonGroup({
  ariaLabel,
  className = '',
  children,
  ...props
}: ToggleButtonGroupProps) {
  return (
    <div role="group" aria-label={ariaLabel} {...props} className={className}>
      {children}
    </div>
  );
}

export interface ToggleButtonProps extends Omit<
  React.ButtonHTMLAttributes<HTMLButtonElement>,
  'type' | 'aria-pressed'
> {
  pressed: boolean;
}

export const ToggleButton = React.forwardRef<HTMLButtonElement, ToggleButtonProps>(
  function ToggleButton({ pressed, className = '', children, ...props }, ref) {
    return (
      <button
        ref={ref}
        type="button"
        aria-pressed={pressed}
        {...props}
        className={`focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-blue-500/40 ${className}`.trim()}
      >
        {children}
      </button>
    );
  }
);
