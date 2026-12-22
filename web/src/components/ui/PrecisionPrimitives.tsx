import { createContext, useContext, useLayoutEffect, useRef } from 'react';
import type React from 'react';
import { createPortal } from 'react-dom';
import { MoreHorizontal } from 'lucide-react';
import { useAnimatedPresence } from '../../hooks/useAnimatedPresence';
import { splitMiddlePath } from '../../utils/pathTruncate';
import { PathDisplay } from './PathDisplay';
import { PopoverMenu, PopoverMenuItem, PopoverMenuSeparator } from './PopoverMenu';

export interface MetaTagProps {
  children: React.ReactNode;
  className?: string;
  title?: string;
}

export function MetaTag({ children, className = '', title }: MetaTagProps) {
  return (
    <span
      title={title}
      className={`inline-flex items-center gap-1 rounded-[5px] border border-border-default bg-surface-subtle px-1.5 py-0.5 font-mono text-[11px] leading-[15px] text-ink-secondary whitespace-nowrap tabular-nums ${className}`.trim()}
    >
      {children}
    </span>
  );
}

export type StatusTone = 'good' | 'warn' | 'bad' | 'neutral';

const DOT_TONE_CLS: Record<StatusTone, string> = {
  good: 'bg-indicator-good',
  warn: 'bg-indicator-warn',
  bad: 'bg-indicator-bad',
  neutral: 'bg-indicator-neutral',
};

const PULSE_TONE_CLS: Record<StatusTone, string> = {
  good: 'border-indicator-good/60',
  warn: 'border-indicator-warn/60',
  bad: 'border-indicator-bad/60',
  neutral: 'border-indicator-neutral/50',
};

export interface StatusDotLabelProps {
  tone: StatusTone;
  label: React.ReactNode;
  pulse?: boolean;
  className?: string;
  labelClassName?: string;
}

export function StatusDotLabel({
  tone,
  label,
  pulse = false,
  className = '',
  labelClassName = 'text-ink-secondary',
}: StatusDotLabelProps) {
  return (
    <span
      className={`inline-flex items-center gap-1.5 text-xs leading-none whitespace-nowrap ${className}`.trim()}
    >
      <span className="relative inline-flex h-1.5 w-1.5 shrink-0">
        {pulse && (
          <span
            aria-hidden="true"
            className={`status-pulse-ring absolute -inset-[3px] rounded-full border ${PULSE_TONE_CLS[tone]}`}
          />
        )}
        <span
          aria-hidden="true"
          className={`relative inline-block h-1.5 w-1.5 rounded-full ${DOT_TONE_CLS[tone]}`}
        />
      </span>
      <span className={labelClassName}>{label}</span>
    </span>
  );
}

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
        className={`${baseCls} hover:bg-surface-subtle/50 cursor-pointer ${className}`.trim()}
      >
        {inner}
      </button>
    );
  }

  return <div className={`${baseCls} hover:bg-surface-subtle/40 ${className}`.trim()}>{inner}</div>;
}

export function FormattedPath({ path, className = '' }: { path: string; className?: string }) {
  const normalized = path || '/';
  const idx = Math.max(normalized.lastIndexOf('/'), normalized.lastIndexOf('\\'));
  if (idx <= 0 || idx === normalized.length - 1) {
    return <PathDisplay value={normalized} className={className} />;
  }
  const sep = normalized[idx];
  const parentParts = normalized.slice(0, idx).split(sep);
  const leaf = normalized.slice(idx + 1);
  const leafSplit = splitMiddlePath(leaf);
  return (
    <PathDisplay value={normalized} className={className}>
      <span className="inline-flex min-w-0 max-w-full overflow-hidden items-baseline">
        <span className="min-w-0 truncate" data-path-head="">
          {parentParts.map((part, i) => (
            <span key={`${part}-${i}`}>
              {i > 0 && <span className="text-ink-subtle/60">{sep}</span>}
              <span className="text-ink-muted">{part}</span>
            </span>
          ))}
        </span>
        <span className="shrink-0 text-ink-subtle/60">{sep}</span>
        {leafSplit.tail ? (
          <span className="inline-flex min-w-0 max-w-[65%] overflow-hidden items-baseline text-ink-primary">
            <span className="min-w-0 overflow-hidden text-ellipsis whitespace-pre">
              {leafSplit.head}
            </span>
            <span
              className="shrink-0 max-w-[65%] overflow-hidden text-ellipsis whitespace-pre"
              data-path-tail=""
            >
              {leafSplit.tail}
            </span>
          </span>
        ) : (
          <span
            className="shrink-0 max-w-[65%] overflow-hidden text-ellipsis whitespace-pre text-ink-primary"
            data-path-tail=""
          >
            {leaf}
          </span>
        )}
      </span>
    </PathDisplay>
  );
}

const FLOATING_DOCK_SCROLL_VAR = '--scroll-pad-floating-dock';
const FLOATING_DOCK_GAP_AND_BUFFER_REM = 2;
const FLOATING_DOCK_GAP_AND_BUFFER_PX = 32;
const FLOATING_DOCK_SMALL_VIEWPORT_PX = 640;

interface FloatingDockMeasurement {
  rankPx: number;
  cssValue: string;
}

const activeFloatingDocks = new Map<symbol, FloatingDockMeasurement>();

function getStaticFloatingDockFallback(): FloatingDockMeasurement {
  const isSmallViewport =
    typeof window !== 'undefined' && window.innerWidth < FLOATING_DOCK_SMALL_VIEWPORT_PX;
  if (isSmallViewport) {
    return {
      rankPx: 168,
      cssValue: 'calc(10.5rem + env(safe-area-inset-bottom, 0px))',
    };
  }
  return {
    rankPx: 112,
    cssValue: 'calc(7rem + env(safe-area-inset-bottom, 0px))',
  };
}

function buildMeasuredFloatingDockPadding(height: number): FloatingDockMeasurement {
  const roundedPx = Math.ceil(height);
  return {
    rankPx: roundedPx + FLOATING_DOCK_GAP_AND_BUFFER_PX,
    cssValue: `calc(${roundedPx}px + ${FLOATING_DOCK_GAP_AND_BUFFER_REM}rem + env(safe-area-inset-bottom, 0px))`,
  };
}

function readFloatingDockHeight(node: HTMLElement, entry?: ResizeObserverEntry): number {
  if (entry) {
    const borderBox = Array.isArray(entry.borderBoxSize)
      ? entry.borderBoxSize[0]
      : entry.borderBoxSize;
    if (borderBox && typeof borderBox.blockSize === 'number' && borderBox.blockSize > 0) {
      return borderBox.blockSize;
    }
    if (entry.contentRect && entry.contentRect.height > 0) {
      return entry.contentRect.height;
    }
  }
  const rectHeight = node.getBoundingClientRect().height;
  if (rectHeight > 0) return rectHeight;
  return node.offsetHeight;
}

function syncFloatingDockScrollPadding(): void {
  if (typeof document === 'undefined' || !document.documentElement) return;
  let best: FloatingDockMeasurement | null = null;
  for (const entry of activeFloatingDocks.values()) {
    if (!best || entry.rankPx > best.rankPx) {
      best = entry;
    }
  }
  document.documentElement.style.setProperty(
    FLOATING_DOCK_SCROLL_VAR,
    best ? best.cssValue : '0px'
  );
}

export function FloatingActionDock({
  visible,
  label,
  children,
  className = '',
}: {
  visible: boolean;
  label: string;
  children: React.ReactNode;
  className?: string;
}) {
  const { mounted, state, onAnimationEnd } = useAnimatedPresence(visible);
  const lastChildrenRef = useRef<React.ReactNode>(children);
  const containerRef = useRef<HTMLDivElement | null>(null);
  const dockRef = useRef<HTMLDivElement | null>(null);
  const dockIdRef = useRef<symbol | null>(null);
  if (!dockIdRef.current) {
    dockIdRef.current = Symbol('FloatingActionDock');
  }
  const isClosing = state === 'closed';

  if (visible) {
    lastChildrenRef.current = children;
  }

  useLayoutEffect(() => {
    const node = containerRef.current;
    if (!node) return;
    node.inert = isClosing;
    if (isClosing) {
      node.setAttribute('inert', '');
      if (node.contains(document.activeElement)) {
        (document.activeElement as HTMLElement).blur();
      }
    } else {
      node.removeAttribute('inert');
    }
  }, [isClosing]);

  useLayoutEffect(() => {
    const dockId = dockIdRef.current!;
    const dockNode = dockRef.current;
    if (!visible || !mounted || !dockNode || typeof document === 'undefined') {
      return;
    }

    const publishHeight = (height: number) => {
      activeFloatingDocks.set(
        dockId,
        height > 0 ? buildMeasuredFloatingDockPadding(height) : getStaticFloatingDockFallback()
      );
      syncFloatingDockScrollPadding();
    };

    if (typeof ResizeObserver === 'function') {
      publishHeight(readFloatingDockHeight(dockNode));
      const observer = new ResizeObserver((entries) => {
        const entry = entries[entries.length - 1];
        publishHeight(readFloatingDockHeight(dockNode, entry));
      });
      observer.observe(dockNode);
      return () => {
        observer.disconnect();
        activeFloatingDocks.delete(dockId);
        syncFloatingDockScrollPadding();
      };
    }

    const publishFallback = () => {
      activeFloatingDocks.set(dockId, getStaticFloatingDockFallback());
      syncFloatingDockScrollPadding();
    };

    publishFallback();
    if (typeof window !== 'undefined') {
      window.addEventListener('resize', publishFallback);
    }
    return () => {
      if (typeof window !== 'undefined') {
        window.removeEventListener('resize', publishFallback);
      }
      activeFloatingDocks.delete(dockId);
      syncFloatingDockScrollPadding();
    };
  }, [visible, mounted]);

  if (!mounted || typeof document === 'undefined' || !document.body) return null;

  const renderedChildren = visible ? children : lastChildrenRef.current;

  return createPortal(
    <div
      ref={containerRef}
      aria-hidden={isClosing || undefined}
      className="fixed inset-x-0 bottom-[calc(1rem+env(safe-area-inset-bottom,0px))] z-40 flex justify-center px-3 sm:px-4 pointer-events-none"
    >
      <div
        ref={dockRef}
        role="region"
        aria-label={label}
        data-state={state}
        onAnimationEnd={onAnimationEnd}
        onClickCapture={
          isClosing
            ? (event) => {
                event.preventDefault();
                event.stopPropagation();
              }
            : undefined
        }
        className={`${
          isClosing ? 'pointer-events-none' : 'pointer-events-auto'
        } w-full sm:w-auto max-w-full rounded-xl border border-border-strong bg-surface-card/95 backdrop-blur-md px-3.5 py-2 shadow-popover flex flex-wrap items-center justify-center sm:justify-start gap-2 text-xs data-[state=open]:animate-bar-in data-[state=closed]:animate-bar-out ${className}`.trim()}
      >
        {renderedChildren}
      </div>
    </div>,
    document.body
  );
}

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
      {items.map((item) => (
        <div key={item.key}>
          {item.separatorBefore && <PopoverMenuSeparator className="my-1 h-px bg-border-subtle" />}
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
            {item.icon && <span className="shrink-0 opacity-80">{item.icon}</span>}
            <span className="truncate">{item.label}</span>
          </PopoverMenuItem>
        </div>
      ))}
    </PopoverMenu>
  );
}
