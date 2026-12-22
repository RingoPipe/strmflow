import type { DragEventHandler } from 'react';
import { ChevronRight } from 'lucide-react';
import { compactTargetCls } from './styles';

export interface BreadcrumbNavItem {
  key: string;
  label: string;
  onClick: () => void;
  title?: string;
  className?: string;
  onDragOver?: DragEventHandler<HTMLButtonElement>;
  onDragLeave?: DragEventHandler<HTMLButtonElement>;
  onDrop?: DragEventHandler<HTMLButtonElement>;
}

export interface BreadcrumbNavProps {
  items: BreadcrumbNavItem[];
  'aria-label'?: string;
  className?: string;
  listClassName?: string;
  itemClassName?: string;
  buttonClassName?: string;
  separatorClassName?: string;
}

export function BreadcrumbNav({
  items,
  'aria-label': ariaLabel = '目录路径',
  className,
  listClassName = 'flex flex-wrap items-center gap-1 list-none m-0 p-0',
  itemClassName = 'inline-flex items-center gap-1',
  buttonClassName = `${compactTargetCls} px-1 text-ink-info hover:underline font-medium`,
  separatorClassName = 'h-3.5 w-3.5 text-ink-muted shrink-0',
}: BreadcrumbNavProps) {
  return (
    <nav aria-label={ariaLabel} className={className}>
      <ol className={listClassName}>
        {items.map((item, idx) => {
          const isCurrent = idx === items.length - 1;
          return (
            <li key={item.key} className={itemClassName}>
              {idx > 0 && <ChevronRight className={separatorClassName} aria-hidden="true" />}
              <button
                type="button"
                aria-current={isCurrent ? 'location' : undefined}
                title={item.title}
                onClick={item.onClick}
                onDragOver={item.onDragOver}
                onDragLeave={item.onDragLeave}
                onDrop={item.onDrop}
                className={item.className ?? buttonClassName}
              >
                {item.label}
              </button>
            </li>
          );
        })}
      </ol>
    </nav>
  );
}
