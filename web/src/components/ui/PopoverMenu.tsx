import React, { useCallback, useRef, useState } from 'react';
import * as DropdownMenu from '@radix-ui/react-dropdown-menu';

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

const TABBABLE_SELECTOR = [
  'a[href]',
  'area[href]',
  'button:not([disabled])',
  'input:not([disabled]):not([type="hidden"])',
  'select:not([disabled])',
  'textarea:not([disabled])',
  'iframe',
  'summary',
  '[tabindex]:not([tabindex="-1"])',
  '[contenteditable]:not([contenteditable="false"])',
].join(', ');

type DropdownMenuContentPropsWithOpenAutoFocus = DropdownMenu.DropdownMenuContentProps & {
  onOpenAutoFocus?: (event: Event) => void;
};

const DropdownMenuContent = DropdownMenu.Content as React.ForwardRefExoticComponent<
  DropdownMenuContentPropsWithOpenAutoFocus & React.RefAttributes<HTMLDivElement>
>;

function isTabbable(el: HTMLElement, excludeRoot: HTMLElement | null): boolean {
  if (excludeRoot?.contains(el)) return false;
  if (el.tabIndex < 0) return false;
  if (el.matches(':disabled')) return false;
  if (window.getComputedStyle(el).visibility === 'hidden') return false;
  for (let cur: HTMLElement | null = el; cur; cur = cur.parentElement) {
    if (
      cur.hidden ||
      cur.hasAttribute('inert') ||
      cur.getAttribute('aria-hidden') === 'true' ||
      window.getComputedStyle(cur).display === 'none'
    ) {
      return false;
    }
  }
  return true;
}

function findAdjacentTabbable(
  triggerEl: HTMLElement | null,
  direction: 1 | -1,
  excludeRoot: HTMLElement | null
): HTMLElement | null {
  if (!triggerEl) return null;
  const candidates = Array.from(document.querySelectorAll<HTMLElement>(TABBABLE_SELECTOR)).filter(
    (el) => el === triggerEl || isTabbable(el, excludeRoot)
  );
  const idx = candidates.indexOf(triggerEl);
  if (idx === -1) return null;
  return candidates[idx + direction] ?? null;
}

export function PopoverMenu({
  trigger,
  open,
  onOpenChange,
  disabled,
  ariaLabel,
  side = 'bottom',
  align = 'end',
  sideOffset = 4,
  collisionPadding = 8,
  container,
  onCloseAutoFocus,
  className = '',
  children,
}: PopoverMenuProps) {
  const isControlled = open !== undefined;
  const [internalOpen, setInternalOpen] = useState(false);
  const resolvedOpen = isControlled ? open : internalOpen;
  const triggerRef = useRef<HTMLButtonElement | null>(null);
  const contentRef = useRef<HTMLDivElement | null>(null);
  const tabDirectionRef = useRef<1 | -1 | null>(null);

  const handleOpenChange = useCallback(
    (nextOpen: boolean) => {
      if (nextOpen) {
        tabDirectionRef.current = null;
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
          onOpenAutoFocus={(e) => {
            const content = contentRef.current;
            const targetItem =
              content?.querySelector<HTMLElement>(
                '[role="menuitemradio"][aria-checked="true"]:not([data-disabled]):not([aria-disabled="true"]):not(:disabled)'
              ) ??
              content?.querySelector<HTMLElement>(
                '[role="menuitem"]:not([data-disabled]):not([aria-disabled="true"]):not(:disabled), [role="menuitemradio"]:not([data-disabled]):not([aria-disabled="true"]):not(:disabled), [role="menuitemcheckbox"]:not([data-disabled]):not([aria-disabled="true"]):not(:disabled)'
              );
            if (targetItem) {
              e.preventDefault();
              targetItem.focus({ preventScroll: true });
            }
          }}
          onCloseAutoFocus={(e) => {
            onCloseAutoFocus?.(e);
            if (e.defaultPrevented) {
              tabDirectionRef.current = null;
              return;
            }
            const direction = tabDirectionRef.current;
            tabDirectionRef.current = null;
            if (direction !== null) {
              const target = findAdjacentTabbable(
                triggerRef.current,
                direction,
                contentRef.current
              );
              if (target) {
                target.focus();
                if (document.activeElement === target) {
                  e.preventDefault();
                }
              }
            }
          }}
          onKeyDown={(e) => {
            if (e.key === 'Tab' && !e.altKey && !e.ctrlKey && !e.metaKey) {
              tabDirectionRef.current = e.shiftKey ? -1 : 1;
              handleOpenChange(false);
            }
          }}
          className={`z-[80] focus:outline-none data-[state=open]:animate-popover-in data-[state=closed]:animate-popover-out ${className}`}
        >
          {children}
        </DropdownMenuContent>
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

export interface PopoverMenuRadioGroupProps {
  value: string;
  onValueChange: (value: string) => void;
  className?: string;
  children: React.ReactNode;
}

export function PopoverMenuRadioGroup({
  value,
  onValueChange,
  className = '',
  children,
}: PopoverMenuRadioGroupProps) {
  return (
    <DropdownMenu.RadioGroup value={value} onValueChange={onValueChange} className={className}>
      {children}
    </DropdownMenu.RadioGroup>
  );
}

export interface PopoverMenuRadioItemProps {
  value: string;
  disabled?: boolean;
  onSelect?: (event: Event) => void;
  className?: string;
  children: React.ReactNode;
}

export function PopoverMenuRadioItem({
  value,
  disabled,
  onSelect,
  className = '',
  children,
}: PopoverMenuRadioItemProps) {
  return (
    <DropdownMenu.RadioItem
      value={value}
      disabled={disabled}
      onSelect={onSelect}
      className={className}
    >
      {children}
    </DropdownMenu.RadioItem>
  );
}
