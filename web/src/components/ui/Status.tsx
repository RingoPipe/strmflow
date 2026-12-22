import { useEffect, useRef, useState, type ReactNode } from 'react';

export interface LiveStatusProps {
  message?: string;
  children?: ReactNode;
  role?: 'status' | 'log';
  atomic?: boolean;
  debounceMs?: number;
  ready?: boolean;
  visuallyHidden?: boolean;
  className?: string;
}

export function LiveStatus({
  message,
  children,
  role = 'status',
  atomic,
  debounceMs = 0,
  ready = true,
  visuallyHidden = false,
  className = '',
}: LiveStatusProps) {
  const [liveReady, setLiveReady] = useState(false);
  const [announcedMessage, setAnnouncedMessage] = useState('');
  const hasBaselineRef = useRef(false);
  const lastMessageRef = useRef('');

  useEffect(() => {
    setLiveReady(true);
  }, []);

  useEffect(() => {
    if (message === undefined || !ready) return;

    if (!hasBaselineRef.current) {
      hasBaselineRef.current = true;
      lastMessageRef.current = message;
      return;
    }

    if (message === lastMessageRef.current) return;

    if (debounceMs <= 0) {
      lastMessageRef.current = message;
      setAnnouncedMessage(message);
      return;
    }

    const timer = window.setTimeout(() => {
      lastMessageRef.current = message;
      setAnnouncedMessage(message);
    }, debounceMs);

    return () => window.clearTimeout(timer);
  }, [message, ready, debounceMs]);

  const resolvedAtomic = atomic ?? role !== 'log';
  const resolvedClassName = [visuallyHidden ? 'sr-only' : '', className].filter(Boolean).join(' ');

  return (
    <div
      role={role}
      aria-live={liveReady ? 'polite' : 'off'}
      aria-atomic={resolvedAtomic ? 'true' : 'false'}
      className={resolvedClassName || undefined}
    >
      {message !== undefined ? announcedMessage : children}
    </div>
  );
}

export interface StatusDotProps {
  on: boolean;
  label?: string;
  statusText?: string;
  statusTextHidden?: boolean;
  pulse?: boolean;
  live?: boolean;
}

export function StatusDot({
  on,
  label,
  statusText,
  statusTextHidden = false,
  pulse = false,
  live = false,
}: StatusDotProps) {
  const [liveReady, setLiveReady] = useState(false);

  useEffect(() => {
    if (!live) return;
    setLiveReady(true);
  }, [live]);

  return (
    <span
      role={live ? 'status' : undefined}
      aria-live={live ? (liveReady ? 'polite' : 'off') : undefined}
      aria-atomic={live ? 'true' : undefined}
      className="inline-flex items-center gap-1.5 text-xs leading-none"
    >
      <span className="relative inline-flex h-3.5 w-3.5 shrink-0 items-center justify-center">
        {on && pulse && (
          <span
            aria-hidden="true"
            className="status-pulse-ring absolute inset-0.5 rounded-full bg-indicator-good/40"
          />
        )}
        {on ? (
          <svg
            aria-hidden="true"
            data-status-icon="on"
            viewBox="0 0 20 20"
            fill="currentColor"
            className="relative h-3.5 w-3.5 text-indicator-good transition-colors duration-200"
          >
            <path
              fillRule="evenodd"
              clipRule="evenodd"
              d="M10 18a8 8 0 100-16 8 8 0 000 16zm3.707-9.293a1 1 0 00-1.414-1.414L9 10.586 7.707 9.293a1 1 0 00-1.414 1.414l2 2a1 1 0 001.414 0l4-4z"
            />
          </svg>
        ) : (
          <svg
            aria-hidden="true"
            data-status-icon="off"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth={2}
            className="relative h-3.5 w-3.5 text-indicator-neutral transition-colors duration-200"
          >
            <circle cx="12" cy="12" r="9" />
            <path d="M8.5 12h7" strokeLinecap="round" />
          </svg>
        )}
      </span>
      {label && <span className={on ? 'text-ink-secondary' : 'text-ink-muted'}>{label}</span>}
      {statusText &&
        (statusTextHidden ? (
          <span className="sr-only">{statusText}</span>
        ) : (
          <span
            className={`text-[11px] font-medium ${
              on ? 'text-emerald-700 dark:text-emerald-400' : 'text-ink-muted'
            }`}
          >
            {label ? `· ${statusText}` : statusText}
          </span>
        ))}
    </span>
  );
}

export function Skeleton({ className = '' }: { className?: string }) {
  return <div aria-hidden="true" className={`skeleton-shimmer rounded-md ${className}`} />;
}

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

export interface SkeletonKpiCardProps {
  label?: string;
  showIcon?: boolean;
  className?: string;
}

export function SkeletonKpiCard({
  label = '加载中...',
  showIcon = false,
  className = '',
}: SkeletonKpiCardProps) {
  return (
    <div
      role="status"
      aria-busy="true"
      className={`rounded-xl border border-border-default surface-card px-5 py-4 space-y-3 ${className}`}
    >
      <span className="sr-only">{label}</span>
      <div className="flex items-center justify-between gap-2" aria-hidden="true">
        <Skeleton className="h-3.5 w-24" />
        {showIcon && <Skeleton className="h-8 w-8 rounded-lg shrink-0" />}
      </div>
      <Skeleton className="h-7 w-24" />
      <Skeleton className="h-3 w-32" />
    </div>
  );
}

const TEXT_LINE_WIDTHS = ['w-full', 'w-11/12', 'w-4/5', 'w-full', 'w-5/6', 'w-2/3'] as const;

export interface SkeletonTextBlockProps {
  lines?: number;
  label?: string;
  className?: string;
}

export function SkeletonTextBlock({
  lines = 8,
  label = '加载中...',
  className = 'p-4 space-y-2.5',
}: SkeletonTextBlockProps) {
  return (
    <div
      role="status"
      aria-busy="true"
      className={`rounded-lg border border-border-default bg-surface-subtle/40 ${className}`}
    >
      <span className="sr-only">{label}</span>
      {Array.from({ length: lines }, (_, idx) => (
        <Skeleton
          key={idx}
          className={`h-3.5 ${
            idx === lines - 1 ? 'w-2/5' : TEXT_LINE_WIDTHS[idx % TEXT_LINE_WIDTHS.length]
          }`}
        />
      ))}
    </div>
  );
}
