import type React from 'react';
import type * as DropdownMenu from '@radix-ui/react-dropdown-menu';

export interface PopoverMenuProps {
  trigger: React.ReactElement;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  disabled?: boolean;
  ariaLabel?: string;
  side?: 'top' | 'right' | 'bottom' | 'left';
  align?: 'start' | 'center' | 'end';
  sideOffset?: number;
  collisionPadding?: number;
  container?: HTMLElement | null;
  onCloseAutoFocus?: (event: Event) => void;
  className?: string;
  children: React.ReactNode;
}

export type DropdownMenuContentPropsWithOpenAutoFocus = DropdownMenu.DropdownMenuContentProps & {
  onOpenAutoFocus?: (event: Event) => void;
};

export interface PopoverMenuItemProps {
  onSelect?: (event: Event) => void;
  disabled?: boolean;
  variant?: 'default' | 'danger';
  className?: string;
  children: React.ReactNode;
}

export interface PopoverMenuSeparatorProps {
  className?: string;
}

export interface PopoverMenuRadioGroupProps {
  value: string;
  onValueChange: (value: string) => void;
  className?: string;
  children: React.ReactNode;
}

export interface PopoverMenuRadioItemProps {
  value: string;
  disabled?: boolean;
  onSelect?: (event: Event) => void;
  className?: string;
  children: React.ReactNode;
}
