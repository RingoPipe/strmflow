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

function isTabbable(el: HTMLElement, excludeRoot: HTMLElement | null): boolean {
  if (excludeRoot?.contains(el)) return false;
  if (el.tabIndex < 0) return false;
  if (el.hidden || el.closest('[hidden], [inert], [aria-hidden="true"]')) return false;
  const style = window.getComputedStyle(el);
  if (style.display === 'none' || style.visibility === 'hidden') return false;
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

  const handleContentRef = useCallback((node: HTMLDivElement | null) => {
    contentRef.current = node;
    if (!node) return;
    const firstItem = node.querySelector<HTMLElement>('[role="menuitem"]:not([data-disabled])');
    firstItem?.focus();
  }, []);

  return (
    <DropdownMenu.Root open={resolvedOpen} onOpenChange={handleOpenChange} modal={false}>
      <DropdownMenu.Trigger ref={triggerRef} disabled={disabled} asChild>
        {trigger}
      </DropdownMenu.Trigger>
      <DropdownMenu.Portal>
        <DropdownMenu.Content
          ref={handleContentRef}
          side={side}
          align={align}
          sideOffset={sideOffset}
          collisionPadding={collisionPadding}
          loop
          {...(ariaLabel ? { 'aria-label': ariaLabel, 'aria-labelledby': undefined } : {})}
          onCloseAutoFocus={(e) => {
            const direction = tabDirectionRef.current;
            tabDirectionRef.current = null;
            if (direction !== null) {
              const target = findAdjacentTabbable(
                triggerRef.current,
                direction,
                contentRef.current
              );
              if (target) {
                e.preventDefault();
                target.focus();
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
