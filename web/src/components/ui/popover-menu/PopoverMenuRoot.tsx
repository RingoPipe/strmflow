import React from 'react';
import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import { DEFAULT_POPOVER_POSITIONING, resolvePopoverContentClassName } from './positioning';
import type { DropdownMenuContentPropsWithOpenAutoFocus, PopoverMenuProps } from './types';
import { usePopoverMenuFocus } from './usePopoverMenuFocus';

const DropdownMenuContent = DropdownMenu.Content as React.ForwardRefExoticComponent<
  DropdownMenuContentPropsWithOpenAutoFocus & React.RefAttributes<HTMLDivElement>
>;

export function PopoverMenu({
  trigger,
  open,
  onOpenChange,
  disabled,
  ariaLabel,
  side = DEFAULT_POPOVER_POSITIONING.side,
  align = DEFAULT_POPOVER_POSITIONING.align,
  sideOffset = DEFAULT_POPOVER_POSITIONING.sideOffset,
  collisionPadding = DEFAULT_POPOVER_POSITIONING.collisionPadding,
  container,
  onCloseAutoFocus,
  className = '',
  children,
}: PopoverMenuProps) {
  const {
    resolvedOpen,
    triggerRef,
    contentRef,
    handleOpenChange,
    handleOpenAutoFocus,
    handleCloseAutoFocus,
    handleKeyDown,
  } = usePopoverMenuFocus({ open, onOpenChange, disabled, onCloseAutoFocus });

  return (
    <DropdownMenu.Root open={resolvedOpen} onOpenChange={handleOpenChange} modal={false}>
      <DropdownMenu.Trigger ref={triggerRef} disabled={disabled} asChild>
        {trigger}
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal container={container}>
        <DropdownMenuContent
          ref={contentRef}
          side={side}
          align={align}
          sideOffset={sideOffset}
          collisionPadding={collisionPadding}
          loop
          {...(ariaLabel ? { 'aria-label': ariaLabel, 'aria-labelledby': undefined } : {})}
          onOpenAutoFocus={handleOpenAutoFocus}
          onCloseAutoFocus={handleCloseAutoFocus}
          onKeyDown={handleKeyDown}
          className={resolvePopoverContentClassName(className)}
        >
          {children}
        </DropdownMenuContent>
      </DropdownMenu.Portal>
    </DropdownMenu.Root>
  );
}
