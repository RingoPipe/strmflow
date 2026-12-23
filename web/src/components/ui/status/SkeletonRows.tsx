import { Skeleton } from './Skeleton';

const TABLE_CELL_WIDTHS = ['w-3/4', 'w-5/6', 'w-2/3', 'w-4/5', 'w-1/2', 'w-3/5'] as const;

export interface SkeletonTableRowsProps {
  cols: number;
  rows?: number;
  label?: string;
  cellClassName?: string;
}

export function SkeletonTableRows({
  cols,
  rows = 5,
  label = '加载中...',
  cellClassName = 'px-4 py-3',
}: SkeletonTableRowsProps) {
  return (
    <>
      <tr className="sr-only">
        <td colSpan={cols} role="status" aria-busy="true">
          {label}
        </td>
      </tr>
      {Array.from({ length: rows }, (_, rowIdx) => (
        <tr key={rowIdx} aria-hidden="true">
          {Array.from({ length: cols }, (_, colIdx) => (
            <td key={colIdx} className={cellClassName}>
              <Skeleton
                className={`h-3.5 ${TABLE_CELL_WIDTHS[(rowIdx + colIdx) % TABLE_CELL_WIDTHS.length]}`}
              />
            </td>
          ))}
        </tr>
      ))}
    </>
  );
}

const LIST_PRIMARY_WIDTHS = ['w-3/5', 'w-1/2', 'w-2/3', 'w-2/5', 'w-7/12'] as const;
const LIST_SECONDARY_WIDTHS = ['w-2/5', 'w-1/3', 'w-1/2', 'w-1/4', 'w-5/12'] as const;

export interface SkeletonListRowsProps {
  rows?: number;
  label?: string;
  variant?: 'row' | 'card';
  withAvatar?: boolean;
  avatarClassName?: string;
  className?: string;
}

export function SkeletonListRows({
  rows = 4,
  label = '加载中...',
  variant = 'row',
  withAvatar = false,
  avatarClassName = 'h-10 w-10 rounded-md shrink-0',
  className,
}: SkeletonListRowsProps) {
  const containerCls = className ?? (variant === 'card' ? 'space-y-2' : 'inset-divider-list');

  return (
    <div role="status" aria-busy="true" className={containerCls}>
      <span className="sr-only">{label}</span>
      {Array.from({ length: rows }, (_, idx) => {
        const primaryWidth = LIST_PRIMARY_WIDTHS[idx % LIST_PRIMARY_WIDTHS.length];
        const secondaryWidth = LIST_SECONDARY_WIDTHS[idx % LIST_SECONDARY_WIDTHS.length];
        if (variant === 'card') {
          return (
            <div
              key={idx}
              aria-hidden="true"
              className="rounded-lg border border-border-default surface-card px-3 py-2.5 space-y-2"
            >
              <div className="flex items-center justify-between gap-2">
                <div className="flex items-center gap-2 min-w-0 flex-1">
                  {withAvatar && <Skeleton className={avatarClassName} />}
                  <Skeleton className={`h-3.5 ${primaryWidth}`} />
                </div>
                <Skeleton className="h-2.5 w-2.5 rounded-full shrink-0" />
              </div>
              <div className="flex items-center justify-between gap-2">
                <Skeleton className={`h-2.5 ${secondaryWidth}`} />
                <Skeleton className="h-2.5 w-12 shrink-0" />
              </div>
            </div>
          );
        }
        return (
          <div key={idx} aria-hidden="true" className="flex items-center gap-3.5 px-4 py-3">
            {withAvatar && <Skeleton className={avatarClassName} />}
            <div className="flex-1 min-w-0 space-y-2">
              <Skeleton className={`h-3.5 ${primaryWidth}`} />
              <Skeleton className={`h-3 ${secondaryWidth}`} />
            </div>
            <Skeleton className="h-6 w-14 rounded-md shrink-0" />
          </div>
        );
      })}
    </div>
  );
}
