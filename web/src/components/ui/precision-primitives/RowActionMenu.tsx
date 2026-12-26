import { Fragment } from 'react';
import type React from 'react';
import { MoreHorizontal } from 'lucide-react';
import { PopoverMenu, PopoverMenuItem, PopoverMenuSeparator } from '../PopoverMenu';

export interface RowActionItem {
  key: string;
  label: React.ReactNode;
  icon?: React.ReactNode;
  danger?: boolean;
  disabled?: boolean;
  separatorBefore?: boolean;
  onSelect: () => void;
}

export function RowActionMenu({
  ariaLabel,
  items,
  align = 'end',
  triggerClassName = '',
}: {
  ariaLabel: string;
  items: RowActionItem[];
  align?: 'start' | 'center' | 'end';
  triggerClassName?: string;
}) {
  if (items.length === 0) return null;
  return (
    <PopoverMenu
      ariaLabel={ariaLabel}
      align={align}
      className="min-w-[164px] rounded-xl border border-border-default surface-elevated p-1 shadow-popover"
      trigger={
        <button
          type="button"
          aria-label={ariaLabel}
          className={`inline-flex items-center justify-center h-7 w-7 max-lg:h-11 max-lg:w-11 rounded-md border border-transparent text-ink-muted hover:border-border-default hover:bg-surface-subtle hover:text-ink-primary active:scale-[0.97] transition-[color,background-color,border-color,transform] duration-150 shrink-0 ${triggerClassName}`.trim()}
        >
          <MoreHorizontal className="h-4 w-4" aria-hidden="true" />
        </button>
      }
    >
      {items.map((item, idx) => (
        <Fragment key={item.key}>
          {idx > 0 && item.separatorBefore && (
            <PopoverMenuSeparator className="my-1 h-px bg-border-subtle" />
          )}
          <PopoverMenuItem
            disabled={item.disabled}
            variant={item.danger ? 'danger' : 'default'}
            onSelect={() => item.onSelect()}
            className={`flex w-full items-center gap-2 rounded-lg px-2.5 py-1.5 text-xs font-medium transition-colors ${
              item.danger
                ? 'text-ink-danger hover:bg-surface-danger focus:bg-surface-danger'
                : 'text-ink-secondary hover:bg-surface-subtle hover:text-ink-primary focus:bg-surface-subtle focus:text-ink-primary'
            }`}
          >
            {item.icon && (
              <span className="shrink-0 opacity-80" aria-hidden="true">
                {item.icon}
              </span>
            )}
            <span className="truncate">{item.label}</span>
          </PopoverMenuItem>
        </Fragment>
      ))}
    </PopoverMenu>
  );
}
