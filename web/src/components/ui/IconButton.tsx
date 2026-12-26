import React, { forwardRef } from 'react';

export interface IconButtonProps extends Omit<
  React.ButtonHTMLAttributes<HTMLButtonElement>,
  'aria-label'
> {
  label: string;
  children: React.ReactNode;
}

function hideDecorativeIcons(children: React.ReactNode): React.ReactNode {
  return React.Children.map(children, (child) => {
    if (
      React.isValidElement<{
        'aria-hidden'?: boolean | 'true' | 'false';
        children?: React.ReactNode;
      }>(child)
    ) {
      if (child.type === React.Fragment) {
        return <React.Fragment>{hideDecorativeIcons(child.props.children)}</React.Fragment>;
      }
      return React.cloneElement(child, { 'aria-hidden': true });
    }
    return child;
  });
}

export const IconButton = forwardRef<HTMLButtonElement, IconButtonProps>(function IconButton(
  { label, title, type = 'button', children, ...rest },
  ref
) {
  return (
    <button ref={ref} type={type} aria-label={label} title={title ?? label} {...rest}>
      {hideDecorativeIcons(children)}
    </button>
  );
});
