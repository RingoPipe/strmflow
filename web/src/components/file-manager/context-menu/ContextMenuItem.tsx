import type { ReactNode } from 'react';
import * as DropdownMenu from '@radix-ui/react-dropdown-menu';

export function ContextMenuItem({
  onSelect,
  className,
  disabled,
  children,
}: {
  onSelect: () => void;
  className: string;
  disabled?: boolean;
  children: ReactNode;
}) {
  return (
    <DropdownMenu.Item disabled={disabled} onSelect={onSelect} className={className}>
      {children}
    </DropdownMenu.Item>
  );
}
