import * as DropdownMenu from '@radix-ui/react-dropdown-menu';
import type {
  PopoverMenuItemProps,
  PopoverMenuRadioGroupProps,
  PopoverMenuRadioItemProps,
  PopoverMenuSeparatorProps,
} from './types';

const POPOVER_MENU_ITEM_BASE_CLS =
  'cursor-pointer select-none focus-visible:outline-offset-[-2px] data-[disabled]:pointer-events-none data-[disabled]:opacity-40';

export function PopoverMenuItem({
  onSelect,
  disabled,
  variant = 'default',
  className = '',
  children,
}: PopoverMenuItemProps) {
  const variantCls = variant === 'danger' ? 'focus-visible:outline-focus-ring-danger' : '';
  const mergedClassName = [POPOVER_MENU_ITEM_BASE_CLS, variantCls, className]
    .filter(Boolean)
    .join(' ');

  return (
    <DropdownMenu.Item disabled={disabled} onSelect={onSelect} className={mergedClassName}>
      {children}
    </DropdownMenu.Item>
  );
}

export function PopoverMenuSeparator({ className = '' }: PopoverMenuSeparatorProps) {
  return <DropdownMenu.Separator className={className} />;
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

export function PopoverMenuRadioItem({
  value,
  disabled,
  onSelect,
  className = '',
  children,
}: PopoverMenuRadioItemProps) {
  const mergedClassName = [POPOVER_MENU_ITEM_BASE_CLS, className].filter(Boolean).join(' ');
  return (
    <DropdownMenu.RadioItem
      value={value}
      disabled={disabled}
      onSelect={onSelect}
      className={mergedClassName}
    >
      {children}
    </DropdownMenu.RadioItem>
  );
}
