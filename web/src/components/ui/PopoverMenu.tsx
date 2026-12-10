import React, { useCallback, useRef, useState } from 'react';
import * as DropdownMenu from '@radix-ui/react-dropdown-menu';

export interface PopoverMenuProps {
  trigger: React.ReactElement;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  ariaLabel?: string;
  side?: 'top' | 'right' | 'bottom' | 'left';
  align?: 'start' | 'center' | 'end';
  sideOffset?: number;
  collisionPadding?: number;
  className?: string;
  children: React.ReactNode;
}

export function PopoverMenu({
  trigger,
  open,
  onOpenChange,
  ariaLabel,
  side = 'bottom',
  align = 'end',
  sideOffset = 4,
  collisionPadding = 8,
  className = '',
  children,
}: PopoverMenuProps) {
  const isControlled = open !== undefined;
  const [internalOpen, setInternalOpen] = useState(false);
  const resolvedOpen = isControlled ? open : internalOpen;
  const contentRef = useRef<HTMLDivElement | null>(null);
  const closedByTabRef = useRef(false);

  const handleOpenChange = useCallback(
    (nextOpen: boolean) => {
      if (nextOpen) {
        closedByTabRef.current = false;
      }
      if (!isControlled) {
        setInternalOpen(nextOpen);
      }
      onOpenChange?.(nextOpen);
    },
    [isControlled, onOpenChange]
  );

  return (
    <DropdownMenu.Root open={resolvedOpen} onOpenChange={handleOpenChange} modal={false}>
      <DropdownMenu.Trigger asChild>{trigger}</DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          ref={contentRef}
          side={side}
          align={align}
          sideOffset={sideOffset}
          collisionPadding={collisionPadding}
          loop
          aria-label={ariaLabel}
          aria-labelledby={ariaLabel ? undefined : undefined}
          onFocus={(e) => {
            if (e.target === e.currentTarget) {
              const firstItem = e.currentTarget.querySelector<HTMLElement>(
                '[role="menuitem"]:not([data-disabled])'
              );
              firstItem?.focus();
            }
          }}
          onCloseAutoFocus={(e) => {
            if (closedByTabRef.current) {
              closedByTabRef.current = false;
              e.preventDefault();
            }
          }}
          onKeyDown={(e) => {
            if (e.key === 'Tab') {
              closedByTabRef.current = true;
              handleOpenChange(false);
            }
          }}
          className={`z-[80] focus:outline-none data-[state=open]:animate-popover-in data-[state=closed]:animate-popover-out ${className}`}
        >
          {children}
        </DropdownMenu.Content>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}

export interface PopoverMenuItemProps {
  onSelect?: (event: Event) => void;
  disabled?: boolean;
  className?: string;
  children: React.ReactNode;
}

export function PopoverMenuItem({
  onSelect,
  disabled,
  className = '',
  children,
}: PopoverMenuItemProps) {
  return (
    <DropdownMenu.Item disabled={disabled} onSelect={onSelect} className={className}>
      {children}
    </DropdownMenu.Item>
  );
}

export function PopoverMenuSeparator({ className = '' }: { className?: string }) {
  return <DropdownMenu.Separator className={className} />;
}
