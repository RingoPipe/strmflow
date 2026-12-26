import { createContext, useContext } from 'react';
import type React from 'react';

export interface MetricStripProps {
  children: React.ReactNode;
  columns?: 2 | 3 | 4;
  className?: string;
}

const MetricStripColumnsContext = createContext<2 | 3 | 4>(4);

const GRID_COLS: Record<2 | 3 | 4, string> = {
  2: 'grid-cols-1 sm:grid-cols-2',
  3: 'grid-cols-1 sm:grid-cols-3',
  4: 'grid-cols-2 lg:grid-cols-4',
};

const CELL_DIVIDER_CLS: Record<2 | 3 | 4, string> = {
  2: 'max-sm:[&:not(:first-child)]:border-t max-sm:[&:not(:first-child)]:border-border-subtle sm:[&:nth-child(n+3)]:border-t sm:[&:nth-child(n+3)]:border-border-subtle sm:[&:nth-child(even)]:before:content-[""] sm:[&:nth-child(even)]:before:absolute sm:[&:nth-child(even)]:before:left-0 sm:[&:nth-child(even)]:before:top-3.5 sm:[&:nth-child(even)]:before:bottom-3.5 sm:[&:nth-child(even)]:before:w-px sm:[&:nth-child(even)]:before:bg-border-subtle',
  3: 'max-sm:[&:not(:first-child)]:border-t max-sm:[&:not(:first-child)]:border-border-subtle sm:[&:nth-child(n+4)]:border-t sm:[&:nth-child(n+4)]:border-border-subtle sm:[&:not(:nth-child(3n+1))]:before:content-[""] sm:[&:not(:nth-child(3n+1))]:before:absolute sm:[&:not(:nth-child(3n+1))]:before:left-0 sm:[&:not(:nth-child(3n+1))]:before:top-3.5 sm:[&:not(:nth-child(3n+1))]:before:bottom-3.5 sm:[&:not(:nth-child(3n+1))]:before:w-px sm:[&:not(:nth-child(3n+1))]:before:bg-border-subtle',
  4: 'max-lg:[&:nth-child(n+3)]:border-t max-lg:[&:nth-child(n+3)]:border-border-subtle max-lg:[&:nth-child(even)]:before:content-[""] max-lg:[&:nth-child(even)]:before:absolute max-lg:[&:nth-child(even)]:before:left-0 max-lg:[&:nth-child(even)]:before:top-3.5 max-lg:[&:nth-child(even)]:before:bottom-3.5 max-lg:[&:nth-child(even)]:before:w-px max-lg:[&:nth-child(even)]:before:bg-border-subtle lg:[&:nth-child(n+5)]:border-t lg:[&:nth-child(n+5)]:border-border-subtle lg:[&:not(:nth-child(4n+1))]:before:content-[""] lg:[&:not(:nth-child(4n+1))]:before:absolute lg:[&:not(:nth-child(4n+1))]:before:left-0 lg:[&:not(:nth-child(4n+1))]:before:top-3.5 lg:[&:not(:nth-child(4n+1))]:before:bottom-3.5 lg:[&:not(:nth-child(4n+1))]:before:w-px lg:[&:not(:nth-child(4n+1))]:before:bg-border-subtle',
};

export function MetricStrip({ children, columns = 4, className = '' }: MetricStripProps) {
  return (
    <MetricStripColumnsContext.Provider value={columns}>
      <div
        data-columns={columns}
        className={`grid ${GRID_COLS[columns]} rounded-[13px] border border-border-default surface-card overflow-hidden ${className}`.trim()}
      >
        {children}
      </div>
    </MetricStripColumnsContext.Provider>
  );
}

export interface MetricStripCellProps {
  label: React.ReactNode;
  value: React.ReactNode;
  topRight?: React.ReactNode;
  right?: React.ReactNode;
  sub?: React.ReactNode;
  onClick?: () => void;
  className?: string;
}

export function MetricStripCell({
  label,
  value,
  topRight,
  right,
  sub,
  onClick,
  className = '',
}: MetricStripCellProps) {
  const columns = useContext(MetricStripColumnsContext);
  const baseCls = `relative min-w-0 px-3.5 sm:px-4 py-3 text-left transition-colors duration-150 ${CELL_DIVIDER_CLS[columns]}`;

  const inner = (
    <>
      <div className="flex items-center justify-between gap-2 text-[11.5px] font-medium text-ink-muted">
        <span className="truncate">{label}</span>
        {topRight && <span className="shrink-0">{topRight}</span>}
      </div>
      <div className="mt-1.5 flex items-center justify-between gap-2 min-w-0">
        <div className="flex items-baseline gap-1.5 min-w-0 font-mono tabular-nums">
          <span className="text-[19px] leading-none font-semibold tracking-[-0.03em] text-ink-primary">
            {value}
          </span>
          {sub && <span className="text-[11px] text-ink-muted truncate">{sub}</span>}
        </div>
        {right && <div className="shrink-0">{right}</div>}
      </div>
    </>
  );

  if (onClick) {
    return (
      <button
        type="button"
        onClick={onClick}
        className={`${baseCls} hover:bg-surface-subtle/50 cursor-pointer focus-visible:outline-offset-[-2px] ${className}`.trim()}
      >
        {inner}
      </button>
    );
  }

  return <div className={`${baseCls} hover:bg-surface-subtle/40 ${className}`.trim()}>{inner}</div>;
}
