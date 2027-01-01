import { useEffect, useState } from 'react';
import { RefreshCw, WifiOff } from 'lucide-react';
import { useSseStatus, type SseConnectionStatus } from '../stores/sseLogStore';

interface SseStatusBadgeProps {
  status?: SseConnectionStatus;
  variant?: 'inline' | 'pill';
}

const STATUS_META: Record<
  SseConnectionStatus,
  {
    label: string;
    inlineTextCls: string;
    pillCls: string;
  }
> = {
  connected: {
    label: 'SSE 实时流在线',
    inlineTextCls: 'text-ink-secondary',
    pillCls: 'border-border-success bg-surface-success text-ink-success',
  },
  reconnecting: {
    label: 'SSE 重连中',
    inlineTextCls: 'text-ink-warning font-medium',
    pillCls: 'border-border-warning bg-surface-warning text-ink-warning',
  },
  disconnected: {
    label: 'SSE 已断开',
    inlineTextCls: 'text-ink-danger font-medium',
    pillCls: 'border-border-danger bg-surface-danger text-ink-danger',
  },
};

export function SseStatusBadge({ status: statusProp, variant = 'inline' }: SseStatusBadgeProps) {
  const storeStatus = useSseStatus();
  const rawStatus = statusProp ?? storeStatus;
  const status: SseConnectionStatus = Object.prototype.hasOwnProperty.call(STATUS_META, rawStatus)
    ? rawStatus
    : 'disconnected';
  const meta = STATUS_META[status];
  const [liveReady, setLiveReady] = useState(false);

  useEffect(() => {
    setLiveReady(true);
  }, []);

  const containerCls =
    variant === 'pill'
      ? `inline-flex items-center gap-1.5 rounded-full border px-2.5 py-1 text-xs font-medium leading-none shrink-0 ${meta.pillCls}`
      : 'inline-flex items-center gap-1.5 text-xs leading-none';

  return (
    <span
      role="status"
      aria-live={liveReady ? 'polite' : 'off'}
      aria-atomic="true"
      className={containerCls}
    >
      <span className="relative inline-flex h-3.5 w-3.5 shrink-0 items-center justify-center">
        {status === 'connected' && (
          <>
            <span
              aria-hidden="true"
              className="status-pulse-ring absolute inset-0.5 rounded-full bg-indicator-good/40"
            />
            <svg
              aria-hidden="true"
              data-status-icon="connected"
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
          </>
        )}
        {status === 'reconnecting' && (
          <RefreshCw
            aria-hidden="true"
            data-status-icon="reconnecting"
            className="relative h-3.5 w-3.5 text-ink-warning animate-spin motion-reduce:animate-none"
          />
        )}
        {status === 'disconnected' && (
          <WifiOff
            aria-hidden="true"
            data-status-icon="disconnected"
            className="relative h-3.5 w-3.5 text-ink-danger"
          />
        )}
      </span>
      <span className={variant === 'inline' ? meta.inlineTextCls : undefined}>{meta.label}</span>
    </span>
  );
}
